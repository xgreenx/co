//! `co fidelity` through the binary: the report, the judge once a date, a later
//! run that judges the failed cases again, and the misses, spot check and marks the days feed.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs;
use std::path::PathBuf;
use std::process::{Command, ExitCode};

use clap::Parser;
use co_cli::cmd::fidelity::FidelityArgs;
use co_cli::{Company, Context};
use co_core::company::OWNER;
use co_core::{Build, Decision, Env, Home, SystemClock, Verdict};
use co_fidelity::judge::{Day, Folder};
use co_fixtures::github::Repo;
use co_fixtures::tasks::{TaskFolder, session, verdict_of};
use co_fixtures::{Prepared, Program};
use jiff::civil::Date;
use jiff::tz::TimeZone;
use jiff::{Timestamp, ToSpan};
use serde::{Deserialize, Serialize};
use tempfile::TempDir;

/// A fake `claude -p`: it records the folder it ran in and prints `answer.json` beside it, or fails as a usage limit
/// does without one.
const CLAUDE: &str = "#!/bin/sh\ncat > /dev/null\nhere=$(dirname \"$0\")\npwd -P >> \"$here/calls\"\n\
[ -s \"$here/answer.json\" ] || { echo 'error: usage limit' >&2; exit 1; }\ncat \"$here/answer.json\"\n";

/// A main checkout: the sample company's tables and positions, what the judge is asked, the decisions and the developer's card.
static MAIN: Prepared = Prepared::new("fidelity-main", |main| {
    let build = Build::compiled();
    let copied = Command::new("cp")
        .arg("-R")
        .args([build.path(), &build.path().join("../docs")])
        .arg(main)
        .status()?;
    if !copied.success() {
        return Err(format!("copying the sample: {copied}").into());
    }
    for (path, text) in [
        ("build/fidelity/ask.md", "Judge the decision."),
        ("docs/decisions.md", "# Decisions\n"),
        (".claude/agents/developer.md", "# Developer\n\nTests first.\n"),
    ] {
        let path = main.join(path);
        fs::create_dir_all(path.parent().unwrap_or(main))?;
        fs::write(path, text)?;
    }
    main.init("main");
    main.run(&["add", "."]);
    main.run(&["commit", "-qm", "the company"]);
    Ok(())
});

/// The co command line, holding `co fidelity` alone.
#[derive(Parser)]
struct Line {
    #[command(subcommand)]
    fidelity: FidelityArgs,
}

/// What the fake judge answers.
#[derive(Serialize)]
struct Reply {
    structured_output: Answer,
}

#[derive(Serialize)]
struct Answer {
    label: &'static str,
    rule: &'static str,
    quote: &'static str,
    why: &'static str,
}

/// The report's JSON, the field this test reads.
#[derive(Deserialize)]
struct Written {
    v: u32,
}

/// The staffed task with the peer's long change request on PR 9, a fidelity folder, no transcripts and a fake claude
/// first on PATH.
struct Desk {
    /// The store, kept for the test's length.
    _tasks: TaskFolder,
    scratch: TempDir,
    env: Env,
}

impl Desk {
    fn new() -> Desk {
        let tasks = TaskFolder::open();
        let task = tasks.staffed();
        let verdict = Verdict {
            sha: Some("b".repeat(40)),
            ..verdict_of("developer", Decision::Changes)
        };
        let text = "1. **Bypass**. ".repeat(30);
        tasks
            .append(&task.id, &session("local_peer"), verdict.into(), Some(&text))
            .expect("the peer's change request");
        let scratch = TempDir::new().expect("a scratch folder");
        MAIN.copy(&scratch.path().join("main")).expect("the main checkout");
        let bin = scratch.path().join("bin");
        fs::create_dir_all(&bin).expect("a bin folder");
        bin.join("claude").script(CLAUDE).expect("the fake claude");
        let mut path = bin.into_os_string();
        if let Some(rest) = Env::current().0.get(&OsString::from("PATH")) {
            path.push(":");
            path.push(rest);
        }
        let home = scratch.path().join("home");
        let env = Env(BTreeMap::from([
            (OsString::from("COMPANY_TASKS"), tasks.root().as_os_str().to_owned()),
            (OsString::from("HOME"), home.into_os_string()),
            (OsString::from("PATH"), path),
        ]));
        Desk {
            _tasks: tasks,
            scratch,
            env,
        }
    }

    /// The main checkout.
    fn main(&self) -> PathBuf {
        self.scratch.path().join("main")
    }

    /// `co fidelity <args>`: what it printed, or its refusal.
    fn co(&self, args: &[&str]) -> String {
        let line = Line::try_parse_from(["co", "fidelity"].iter().chain(args)).expect("a fidelity line");
        let mut out = Vec::new();
        let mut ctx = Context {
            company: Company::new(&self.env, Build::at(self.main().join("build")), SystemClock),
            out: &mut out,
        };
        let code = ctx
            .run(line.fidelity)
            .unwrap_or_else(|e| panic!("{args:?}: {}", e.reason()));
        assert_eq!(code, ExitCode::SUCCESS, "{args:?}");
        String::from_utf8(out).expect("text")
    }

    /// The fake judge answers `label` from now on; none fails each call.
    fn answer(&self, label: Option<&'static str>) {
        let path = self.scratch.path().join("bin").join("answer.json");
        let Some(label) = label else {
            fs::write(path, "").expect("no answer");
            return;
        };
        let reply = Reply {
            structured_output: Answer {
                label,
                rule: "D-122",
                quote: "a quote",
                why: "a reason",
            },
        };
        fs::write(path, serde_json::to_vec(&reply).expect("a reply")).expect("the answer");
    }

    /// The folders the fake judge ran in, one per call.
    fn calls(&self) -> Vec<PathBuf> {
        fs::read_to_string(self.scratch.path().join("bin").join("calls"))
            .unwrap_or_default()
            .lines()
            .map(PathBuf::from)
            .collect()
    }

    fn folder(&self) -> PathBuf {
        Home::at(self.scratch.path().join("home")).work().join(".fidelity")
    }
}

/// Today's UTC date, which `co fidelity judge` names its day by.
fn today() -> Date {
    Timestamp::now().to_zoned(TimeZone::UTC).date()
}

/// The posts of a fixture task are stamped on 17 Dec 2026, so a window this long holds them on any day.
const WINDOW: &str = "36500";

#[test]
fn the_report_is_one_line_or_the_whole_json() {
    let desk = Desk::new();
    let line = desk.co(&["--days", WINDOW]);
    assert!(
        line.starts_with("fidelity since ") && line.ends_with(" issues filed\n"),
        "{line}"
    );
    assert!(line.contains("1 PRs, 0 past 3 rounds"), "{line}");
    let written: Written = serde_json::from_str(&desk.co(&["--days", WINDOW, "--json"])).expect("the JSON");
    assert_eq!(written.v, 2);
}

#[test]
fn judge_runs_once_a_date_and_feeds_misses_spot_and_marks() {
    let desk = Desk::new();
    desk.answer(Some("contradicts"));
    let out = desk.co(&["judge", "--days", WINDOW]);
    assert!(out.starts_with("fidelity since "), "{out}");
    assert!(
        out.ends_with("; judge 0 agree, 1 contradict, 0 none of 1; contradicts: developer 1\n"),
        "{out}"
    );
    desk.answer(Some("agrees"));
    let again = desk.co(&["judge", "--days", WINDOW]);
    assert_eq!((again, desk.calls().len()), (out, 1), "the stored line, no judge");
    let folder = fs::canonicalize(desk.folder()).expect("the fidelity folder");
    assert_eq!(
        desk.calls(),
        [folder],
        "the judge runs in the folder, outside any project"
    );
    let missed = desk.co(&["misses", "--since", "2026-01-01"]);
    assert!(missed.contains("developer T-"), "{missed}");
    let days = Folder(desk.folder());
    let day = days.day(today()).expect("the day file").expect("today's day");
    let week_ago = Day {
        date: today().saturating_sub(7.days()),
        ..day
    };
    fs::remove_file(desk.folder().join(format!("{}.json", today()))).expect("today's file goes");
    days.save(&week_ago).expect("a day a week back");
    let spotted = desk.co(&["spot"]);
    assert!(spotted.contains("no marks yet"), "{spotted}");
    let id = spotted
        .split('`')
        .nth(1)
        .filter(|id| id.len() == 12)
        .unwrap_or_else(|| panic!("no case id in {spotted}"));
    desk.co(&["mark", id, "disagree"]);
    let marked = desk.co(&["mark", id, "agree"]);
    assert_eq!(marked, format!("{OWNER} agrees with the judge on 1 of 1 marked\n"));
}

#[test]
fn a_later_run_judges_the_failed_cases_again() {
    let desk = Desk::new();
    desk.answer(None);
    let first = desk.co(&["judge", "--days", WINDOW]);
    assert!(first.contains("(1 failed)"), "{first}");
    desk.answer(Some("agrees"));
    let again = desk.co(&["judge", "--days", WINDOW]);
    assert!(
        again.ends_with("; judge 1 agree, 0 contradict, 0 none of 1\n"),
        "{again}"
    );
    desk.answer(Some("contradicts"));
    let third = desk.co(&["judge", "--days", WINDOW]);
    assert_eq!((third, desk.calls().len()), (again, 2), "judged once, then stored");
}

/// Breaks: take the report's options beside a command, and `--json` goes unheard; or take any number, and a window
/// ends before it begins.
#[test]
fn an_option_no_command_reads_and_a_window_of_no_days_are_refused() {
    let taken = |args: &[&str]| Line::try_parse_from(["co", "fidelity"].iter().chain(args)).is_ok();
    for args in [
        &["--days", "2", "spot"][..],
        &["--json", "judge"],
        &["spot", "--days", "2"],
    ] {
        assert!(!taken(args), "{args:?}");
    }
    for days in ["0", "-1", "nan", "inf", "a week"] {
        assert!(!taken(&[&format!("--days={days}")]), "{days}");
    }
    assert!(taken(&["--days", "0.5"]) && taken(&["judge", "--days", "2"]));
}
