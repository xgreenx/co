//! `co hook write` over a Bash line zsh would misread: the call as it runs, for whom, what the member reads, what is
//! written down, and which form the refusal judges.

use std::collections::BTreeMap;
use std::error::Error;
use std::ffi::OsString;
use std::fs::{self, OpenOptions};
use std::io::Write as _;
use std::os::unix::fs::PermissionsExt as _;
use std::process::ExitCode;

use co_cli::cmd::hook::repaired::Repaired;
use co_cli::cmd::hook::write::{LINE, WriteHook};
use co_cli::{Company, Context};
use co_core::{Build, Env, Home, SystemClock};
use co_fixtures::tasks::{TaskFolder, assigned, session};
use co_store::log::LogRow as _;
use co_store::roster::{Change, FOLDER};
use serde::Deserialize;
use tempfile::TempDir;

type Outcome = Result<(), Box<dyn Error>>;

/// The settings that name the one member.
const ON: &str = "on = true\nmembers = [\"dry-developer\"]\n";

/// A home, a build folder and a store of one developer.
struct Desk {
    home: TempDir,
    build: TempDir,
    tasks: TaskFolder,
    /// Whose calls the hook hears.
    session: &'static str,
}

impl Desk {
    /// The desk whose `shell.toml` is `shell`.
    fn open(shell: &str) -> Result<Desk, Box<dyn Error>> {
        let desk = Desk {
            home: tempfile::tempdir()?,
            build: tempfile::tempdir()?,
            tasks: TaskFolder::open(),
            session: "local_developer",
        };
        fs::write(desk.build.path().join("memory.toml"), "only_way = true\n")?;
        fs::write(desk.build.path().join("shell.toml"), shell)?;
        let hired = Change::Hired {
            at: "2026-12-22T08:00:00+00:00".parse()?,
            session: "local_developer".to_owned(),
            name: "dry-developer".to_owned(),
            role: "developer".to_owned(),
            harness: "claude".to_owned(),
        };
        let folder = desk.tasks.root().join(FOLDER);
        fs::create_dir_all(&folder)?;
        let mut log = OpenOptions::new()
            .append(true)
            .create(true)
            .open(folder.join("events.jsonl"))?;
        writeln!(log, "{}", hired.line()?)?;
        Ok(desk)
    }

    /// What the hook answers to the Bash call of `line`; none when it says nothing.
    fn answer(&self, line: &str) -> Result<Option<Decision>, Box<dyn Error>> {
        self.answer_to("Bash", line)
    }

    /// What the hook answers to the call of `tool` with the command `line`.
    fn answer_to(&self, tool: &str, line: &str) -> Result<Option<Decision>, Box<dyn Error>> {
        let env = Env(BTreeMap::from(
            [
                ("HOME", self.home.path().as_os_str()),
                ("CO_STORE", self.tasks.root().as_os_str()),
                ("CLAUDE_CODE_HOST_SESSION_ID", self.session.as_ref()),
            ]
            .map(|(name, value)| (OsString::from(name), value.to_owned())),
        ));
        let mut out = Vec::new();
        let mut ctx = Context {
            company: Company::new(&env, Build::at(self.build.path()), SystemClock),
            out: &mut out,
        };
        let line = serde_json::to_string(line)?;
        let input = format!(
            r#"{{"session_id":"5f1c-a7","hook_event_name":"PreToolUse","tool_use_id":"toolu_1","cwd":"/work","tool_name":"{tool}","tool_input":{{"command":{line},"timeout":30000,"description":"a look","run_in_background":true}}}}"#
        );
        assert_eq!(WriteHook {}.answer(&mut ctx, &input), Ok(ExitCode::SUCCESS));
        if out.is_empty() {
            return Ok(None);
        }
        Ok(Some(serde_json::from_slice::<Answer>(&out)?.hook_specific_output))
    }

    /// The lines written down.
    fn log(&self) -> Result<Vec<Repaired>, Box<dyn Error>> {
        let path = Repaired::log(&Home::at(self.home.path()));
        if !path.exists() {
            return Ok(Vec::new());
        }
        let log = fs::read_to_string(path)?;
        Ok(log.lines().map(serde_json::from_str).collect::<Result<_, _>>()?)
    }
}

/// The hook's answer, every field named.
#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Answer {
    hook_specific_output: Decision,
}

#[derive(Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
struct Decision {
    hook_event_name: String,
    permission_decision: Option<String>,
    permission_decision_reason: Option<String>,
    updated_input: Option<Given>,
    additional_context: Option<String>,
}

/// The call's whole input.
#[derive(Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
struct Given {
    command: String,
    timeout: u64,
    description: String,
    run_in_background: bool,
}

/// Breaks: leave a field of the input out, answer with a permission, or say nothing to the member.
#[test]
fn a_misread_line_runs_put_right_with_the_rest_of_its_call() -> Outcome {
    let desk = Desk::open(ON)?;
    let answer = desk.answer("git show $REV:crates/a.rs")?;
    let expected = Decision {
        hook_event_name: "PreToolUse".to_owned(),
        updated_input: Some(Given {
            command: "git show ${REV}:crates/a.rs".to_owned(),
            timeout: 30000,
            description: "a look".to_owned(),
            run_in_background: true,
        }),
        additional_context: Some(
            "zsh would have misread this command, so it ran with `${REV}:crates` for `$REV:crates`. The rest ran as \
             you wrote it."
                .to_owned(),
        ),
        ..Decision::default()
    };
    assert_eq!(answer, Some(expected));
    assert_eq!(
        desk.answer("git show ${REV}:crates/a.rs")?,
        None,
        "nothing to put right"
    );
    Ok(())
}

/// Break: leave Monitor out of the tools whose command zsh runs.
#[test]
fn a_monitor_s_command_is_put_right_too() -> Outcome {
    let desk = Desk::open(ON)?;
    let runs = desk
        .answer_to("Monitor", "tail -f $H:logs/a")?
        .and_then(|answer| answer.updated_input)
        .map(|given| given.command);
    assert_eq!(runs.as_deref(), Some("tail -f ${H}:logs/a"));
    Ok(())
}

/// Break: write the log open to others, or without one of the two forms.
#[test]
fn both_forms_are_written_down_for_the_owner_alone() -> Outcome {
    let desk = Desk::open(ON)?;
    desk.answer("cat $H:src/a")?;
    desk.answer("cat a")?;
    let log = desk.log()?;
    let [one] = &log[..] else {
        return Err(format!("{log:?}").into());
    };
    assert_eq!(
        (one.member.as_str(), one.written.as_str(), one.ran.as_str()),
        ("dry-developer", "cat $H:src/a", "cat ${H}:src/a")
    );
    assert_eq!(one.conversation.as_deref(), Some("5f1c-a7"));
    assert_eq!(one.call.as_ref().map(|call| call.0.as_str()), Some("toolu_1"));
    let mode = fs::metadata(Repaired::log(&Home::at(desk.home.path())))?
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600);
    Ok(())
}

/// Break: look the name up on the staff alone, where a manager does not stand.
#[test]
fn a_manager_s_line_is_put_right_under_that_name() -> Outcome {
    let mut desk = Desk::open("on = true\nmembers = [\"manager\"]\n")?;
    assert_eq!(desk.answer("cat $H:src/a")?, None, "a developer's line");
    desk.tasks.create("The menu", &session("local_manager"));
    desk.session = "local_manager";
    let runs = desk
        .answer("cat $H:src/a")?
        .and_then(|answer| answer.updated_input)
        .map(|given| given.command);
    assert_eq!(runs.as_deref(), Some("cat ${H}:src/a"));
    let log = desk.log()?;
    let members: Vec<&str> = log.iter().map(|one| one.member.as_str()).collect();
    assert_eq!(members, ["manager"]);
    desk.session = "local_stranger";
    assert_eq!(desk.answer("cat $H:src/a")?, None, "a session of no member");
    Ok(())
}

/// Breaks: serve nobody without the list, or everybody; leave the manager out.
#[test]
fn without_a_list_every_standing_member_and_the_manager_are_served() -> Outcome {
    let mut desk = Desk::open("on = true\n")?;
    let task = desk.tasks.create("The menu", &session("local_manager"));
    desk.tasks.append(
        &task.id,
        &session("local_manager"),
        assigned("developer", "local_guest", "dry-guest"),
        None,
    )?;
    for (caller, served) in [
        ("local_developer", true),
        ("local_manager", true),
        ("local_guest", false),
        ("local_stranger", false),
    ] {
        desk.session = caller;
        assert_eq!(desk.answer("cat $H:src/a")?.is_some(), served, "{caller}");
    }
    let nobody = Desk::open("on = true\nmembers = []\n")?;
    assert_eq!(nobody.answer("cat $H:src/a")?, None, "a list of nobody");
    Ok(())
}

/// Break: the word or the names unread.
#[test]
fn nobody_else_s_line_changes() -> Outcome {
    for shell in [
        "on = false\nmembers = [\"dry-developer\"]\n",
        "on = true\nmembers = [\"dry-lead\"]\n",
        "members = [\"dry-developer\"]\n",
        "on = false\n",
        "",
    ] {
        let desk = Desk::open(shell)?;
        assert_eq!(desk.answer("cat $H:src/a")?, None, "{shell}");
        assert!(desk.log()?.is_empty(), "{shell}");
    }
    let unread = Desk::open("on = maybe")?;
    let told = unread.answer("cat $H:src/a")?.ok_or("nothing said")?;
    assert_eq!(told.updated_input, None, "the line runs as it was written");
    let desk = Desk::open(ON)?;
    fs::remove_file(desk.build.path().join("shell.toml"))?;
    assert_eq!(desk.answer("cat $H:src/a")?, None, "without the file");
    Ok(())
}

/// Break: judge the line as it was written, or let the change answer in the refusal's place.
#[test]
fn a_refusal_wins_and_both_forms_are_judged_alike() -> Outcome {
    let desk = Desk::open(ON)?;
    for line in [
        "cat $H:src/a > ~/.claude/projects/-tmp-repo/memory/a.md",
        "cat ${H}:src/a > ~/.claude/projects/-tmp-repo/memory/a.md",
    ] {
        let expected = Decision {
            hook_event_name: "PreToolUse".to_owned(),
            permission_decision: Some("deny".to_owned()),
            permission_decision_reason: Some(LINE.to_owned()),
            ..Decision::default()
        };
        assert_eq!(desk.answer(line)?, Some(expected), "{line}");
    }
    Ok(())
}
