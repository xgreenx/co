//! What is built and does not serve yet: which entries are listed, what of them is not true, what waits for a version, and
//! whom a trial past its end asks.

use std::{
    collections::BTreeSet,
    fs,
    path::PathBuf,
    sync::Arc,
};

use co_core::{
    Build,
    TEAM_LEAD,
};
use co_github::{
    FileDiff,
    github::pull_request::Compare,
};
use co_watch::{
    duty::{
        Duty as _,
        Tell,
    },
    unreleased::{
        Asked,
        Merged,
        Switch,
        Trials,
        Unreleased,
    },
};
use jiff::Timestamp;

use crate::duties::Desk;

/// A lint that is off, a table that is not there, and a trial that `ann` leads.
const ENTRIES: &str = r#"
[[feature]]
name = "unused code"
does = "names code that nobody uses"
why = "it found nothing in a week"
needs = "a language with such code"
by = "lead"
switch = { file = "lints.toml", key = "lint.unused-code.mode", off = "off" }

[[feature]]
name = "rest"
does = "gives a member an empty conversation"
why = "the notes are not tried"
needs = "a day of notes"
by = "manager"
switch = { file = "fresh.toml", key = "rest" }

[[feature]]
name = "crashes"
does = "tells of a crash"
why = "it runs beside the old one"
needs = "a week without a wrong word"
by = "ann"
switch = { file = "lints.toml", key = "lint.ask-in-loop.mode", off = "told" }
trial = { until = "2026-12-20", lead = "ann" }
"#;
const LINTS: &str = "[lint.unused-code]\nmode = \"off\"\n[lint.ask-in-loop]\nmode = \"told\"\n[lint.program-start]\nmode = \"refuse\"\n";

impl Desk {
    /// The settings of a company, `files` beside [`ENTRIES`].
    fn settings(&self, files: &[(&str, &str)]) -> Build {
        let folder: PathBuf = self.tasks.root().join("build");
        fs::create_dir_all(&folder).unwrap();
        for (name, text) in files.iter().chain(&[(Unreleased::FILE, ENTRIES)]) {
            fs::write(folder.join(name), text).unwrap();
        }
        Build::at(folder)
    }

    /// The features that the settings `files` keep off and those on trial, each by the first line that is printed of it.
    fn listed(&self, files: &[(&str, &str)]) -> [Vec<String>; 2] {
        let build = self.settings(files);
        let unreleased = Unreleased::of(&build).unwrap().unwrap();
        unreleased.split(&build).unwrap().map(|part| {
            let lines = part.iter().map(ToString::to_string);
            lines
                .map(|feature| feature.lines().next().unwrap().to_owned())
                .collect()
        })
    }
}

/// Breaks: list what the entries say and not what the switches do; take a file that is not there for one that turns its
/// features on; or list a trial among what is off.
#[test]
fn a_feature_is_listed_as_long_as_its_switch_is_off() {
    let desk = Desk::new();
    let unused = "- unused code: names code that nobody uses".to_owned();
    let rest = "- rest: gives a member an empty conversation".to_owned();
    let crashes = "- crashes: tells of a crash".to_owned();
    assert_eq!(
        desk.listed(&[("lints.toml", LINTS)]),
        [vec![unused.clone(), rest], vec![crashes]]
    );

    let on = LINTS.replace("told", "ask");
    let on = [("lints.toml", on.as_str()), ("fresh.toml", "[rest]\n")];
    assert_eq!(desk.listed(&on), [vec![unused], vec![]]);
}

/// Breaks: drop from the text why it is not on, what it needs, who turns it on or the end of a trial.
#[test]
fn an_entry_says_why_what_it_needs_and_who() {
    let desk = Desk::new();
    let build = desk.settings(&[("lints.toml", LINTS)]);
    let unreleased = Unreleased::of(&build).unwrap().unwrap();
    let [_, tried] = unreleased.split(&build).unwrap();
    assert_eq!(
        tried[0].to_string(),
        "- crashes: tells of a crash\n  \
         Not on: it runs beside the old one\n  \
         To turn it on: a week without a wrong word\n  \
         By: ann\n  \
         On trial until 2026-12-20, led by ann"
    );
}

/// Break: take an entry whose reason is empty, and a feature stays off without one.
#[test]
fn an_entry_without_a_reason_is_refused() {
    let desk = Desk::new();
    let build = desk.settings(&[]);
    let file = build.path().join(Unreleased::FILE);
    fs::write(&file, ENTRIES.replace("the notes are not tried", " ")).unwrap();
    let why = Unreleased::of(&build).unwrap_err().to_string();
    assert!(why.contains("it says nothing"), "{why}");
}

/// Breaks: keep silent of an entry whose switch is on; or of a switch that is off without one; or name one twice.
#[test]
fn an_entry_and_its_switch_say_the_same() {
    let desk = Desk::new();
    let faults = |lints: &str| {
        let build = desk.settings(&[("lints.toml", lints)]);
        let off = Switch::modes(&build, "lints.toml").unwrap();
        let unreleased = Unreleased::of(&build).unwrap().unwrap();
        unreleased.faults(&build, &off).unwrap()
    };
    assert_eq!(faults(LINTS), Vec::<String>::new());
    let more = LINTS.replace(
        "unused-code]\nmode = \"off\"",
        "unused-code]\nmode = \"told\"",
    ) + "[lint.stored-form]\nmode = \"off\"\n";
    assert_eq!(
        faults(&more),
        [
            "unused code is on, by `lint.unused-code.mode` of lints.toml: take its entry out",
            "`lint.stored-form.mode` of lints.toml is off, and no entry says why, what it needs and who turns it on",
        ]
    );
}

/// Break: tell a guard that the file leaves out from one that is `false`, and the entry of one that is off is called on.
#[test]
fn a_guard_that_is_left_out_is_off_as_one_that_is_false() {
    let desk = Desk::new();
    let shell = |text: &str, off: &str| {
        let build = desk.settings(&[("shell.toml", text)]);
        let entry = format!(
            "[[feature]]\nname = \"a\"\ndoes = \"b\"\nwhy = \"c\"\nneeds = \"d\"\nby = \"e\"\n\
             switch = {{ file = \"shell.toml\", key = \"closed\"{off} }}\n"
        );
        fs::write(build.path().join(Unreleased::FILE), entry).unwrap();
        let unreleased = Unreleased::of(&build).unwrap().unwrap();
        unreleased.split(&build).unwrap()[0].len()
    };
    for off in ["", ", off = false"] {
        for (text, listed) in [("", 1), ("closed = false\n", 1), ("closed = true\n", 0)] {
            assert_eq!(shell(text, off), listed, "{text:?} beside {off:?}");
        }
    }
}

/// Breaks: call a feature on whose `mode`, which stands above every table, is left out; or a lint off for the same, or on,
/// and not what it starts with.
#[test]
fn a_mode_that_is_left_out_is_off_at_the_top_of_a_file_alone() {
    let desk = Desk::new();
    let listed = |file: &str, key: &str, texts: &[&str]| -> Vec<bool> {
        let build = desk.settings(&[]);
        let entry = format!(
            "[[feature]]\nname = \"a\"\ndoes = \"b\"\nwhy = \"c\"\nneeds = \"d\"\nby = \"e\"\n\
             switch = {{ file = \"{file}\", key = \"{key}\", off = \"off\" }}\n"
        );
        fs::write(build.path().join(Unreleased::FILE), entry).unwrap();
        let unreleased = Unreleased::of(&build).unwrap().unwrap();
        let is_listed = || !unreleased.split(&build).unwrap()[0].is_empty();
        let without = is_listed();
        let stands = texts.iter().map(|text| {
            fs::write(build.path().join(file), text).unwrap();
            assert_eq!(
                unreleased.faults(&build, &[]).unwrap().is_empty(),
                is_listed()
            );
            is_listed()
        });
        [without].into_iter().chain(stands).collect()
    };
    let texts = ["", "mode = \"off\"\n", "mode = \"told\"\n"];
    assert_eq!(
        listed("outside.toml", "mode", &texts),
        [true, true, true, false]
    );
    // Without the file nobody is asked; with it a lint does what it starts with.
    let listed = |lint: &str| {
        let texts = ["", "off", "told"].map(|mode| match mode {
            "" => format!("[lint.{lint}]\n"),
            mode => format!("[lint.{lint}]\nmode = \"{mode}\"\n"),
        });
        let texts = texts.each_ref().map(String::as_str);
        listed("lints.toml", &format!("lint.{lint}.mode"), &texts)
    };
    assert_eq!(listed("ask-in-loop"), [true, false, true, false]);
    assert_eq!(listed("program-start"), [true, true, true, false]);
}

/// Breaks: keep silent of an entry that nothing ends; or refuse a trial that no switch ends.
#[test]
fn an_entry_without_a_switch_has_a_last_day() {
    let desk = Desk::new();
    let build = desk.settings(&[]);
    let entry = "[[feature]]\nname = \"a\"\ndoes = \"b\"\nwhy = \"c\"\nneeds = \"d\"\nby = \"e\"\n";
    let trial = "trial = { until = \"2026-12-20\", lead = \"ann\" }\n";
    let faults = |text: &str| {
        fs::write(build.path().join(Unreleased::FILE), text).unwrap();
        let unreleased = Unreleased::of(&build).unwrap().unwrap();
        unreleased.faults(&build, &[]).unwrap()
    };
    assert_eq!(
        faults(entry),
        ["a names no switch, and no trial with a last day: nobody sees when it is on"]
    );
    assert_eq!(faults(&format!("{entry}{trial}")), Vec::<String>::new());
    let unreleased = Unreleased::of(&build).unwrap().unwrap();
    let [off, tried] = unreleased.split(&build).unwrap();
    assert_eq!((off.len(), tried.len()), (0, 1));
}

/// Breaks: list a note that the version which serves had, moved into the log by a number since; take a file beside the notes
/// for one; cut a title at the end of its line; list a note's second line; or keep silent of a note without its text.
#[test]
fn what_waits_for_a_version_is_what_the_notes_of_main_add() {
    let file = |name: &str, patch: Option<&str>| FileDiff {
        filename: name.to_owned(),
        status: "added".to_owned(),
        previous_filename: None,
        blob: None,
        patch: patch.map(str::to_owned),
        changes: 1,
    };
    let files = vec![
        file(
            "changes/a.changed.md",
            Some(
                "@@ -0,0 +1,2 @@\n+- **A build names the oldest\n+  macOS:** it takes no time.\n",
            ),
        ),
        file(
            "changes/b.do.md",
            Some(
                "@@ -0,0 +1 @@\n+- The page can put a member on a row. It tells them.\n",
            ),
        ),
        file(
            "changes/old.changed.md",
            Some("@@ -1 +0,0 @@\n-- **An old one:** it serves.\n"),
        ),
        file(
            "CHANGELOG.md",
            Some(
                "@@ -7,0 +8,5 @@\n+## 0.11.0\n+\n+- **An old one:** it serves.\n+- **A cut one.** It waits.\n",
            ),
        ),
        file("changes/number.py", Some("@@ -0,0 +1 @@\n+- no note\n")),
        file("changes/big.changed.md", None),
    ];
    let compare = Compare {
        files,
        merge_base: String::new(),
    };
    assert_eq!(
        Merged::of(&compare),
        Merged {
            titles: [
                "A build names the oldest macOS",
                "The page can put a member on a row; it asks something of us first",
                "A cut one",
            ]
            .map(str::to_owned)
            .into(),
            untold: vec!["changes/big.changed.md".to_owned()],
        }
    );
}

/// Breaks: ask on the last day; ask again at each pass; keep silent of a trial that goes on until a later day; ask of a feature
/// that is on; or write to a lead who left.
#[test]
fn a_trial_past_its_end_asks_its_lead_once() {
    let desk = Desk::new();
    desk.hire("local_ann", "ann", "developer");
    let build = desk.settings(&[("lints.toml", LINTS)]);
    let mut told = BTreeSet::new();
    let pass = |told: &mut BTreeSet<Asked>, day: &str| -> Vec<Tell> {
        let mut duty = Trials {
            build: build.clone(),
            store: Arc::clone(desk.store.reading()),
        };
        let now: Timestamp = format!("{day}T00:00:00Z").parse().unwrap();
        duty.pass(told, now).unwrap()
    };

    assert_eq!(pass(&mut told, "2026-12-20"), []);
    let asks = pass(&mut told, "2026-12-21");
    let [ask] = asks.as_slice() else {
        panic!("one ask: {asks:?}")
    };
    assert_eq!((ask.address.as_str(), ask.notice), ("ann", false));
    assert!(ask.text.contains("`lint.ask-in-loop.mode` of lints.toml"));
    assert!(
        ask.text
            .starts_with("**The trial of crashes is over since 2026-12-20: "),
        "{}",
        ask.text
    );
    assert!(
        ask.text
            .contains("take `trial` out or give it a later `until`")
    );
    assert_eq!(pass(&mut told, "2026-12-22"), []);

    let later = ENTRIES
        .replace("2026-12-20", "2026-12-24")
        .replace("lead = \"ann\"", "lead = \"bob\"");
    let file = build.path().join(Unreleased::FILE);
    fs::write(&file, later).unwrap();
    assert_eq!(pass(&mut told, "2026-12-24"), []);
    let asks = pass(&mut told, "2026-12-25");
    assert_eq!(asks.len(), 1);
    assert_eq!(asks[0].address, TEAM_LEAD, "bob is no member");

    let without: String = ENTRIES
        .lines()
        .filter(|line| !line.contains("lint.ask-in-loop.mode"))
        .map(|line| format!("{line}\n"))
        .collect();
    fs::write(&file, without).unwrap();
    let asks = pass(&mut BTreeSet::new(), "2026-12-25");
    assert_eq!(asks.len(), 1);
    assert!(
        asks[0]
            .text
            .contains("give it a later `until`, or take the entry out")
            && !asks[0].text.contains("take `trial` out"),
        "{}",
        asks[0].text
    );
    fs::write(&file, ENTRIES).unwrap();

    fs::write(
        build.path().join("lints.toml"),
        LINTS.replace("told", "ask"),
    )
    .unwrap();
    assert_eq!(pass(&mut BTreeSet::new(), "2026-12-26"), []);
}

/// Break: call a feature on since its switch stands lower than its trial has it.
#[test]
fn a_trial_that_is_switched_off_is_not_on() {
    let desk = Desk::new();
    let build = desk.settings(&[("lints.toml", &LINTS.replace("told", "off"))]);
    let off = Switch::modes(&build, "lints.toml").unwrap();
    let unreleased = Unreleased::of(&build).unwrap().unwrap();
    assert_eq!(
        unreleased.faults(&build, &off).unwrap(),
        Vec::<String>::new()
    );
}
