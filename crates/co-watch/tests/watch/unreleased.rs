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
    SwitchPosition,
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
        Feature,
        Merged,
        Switched,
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
const LINTS: &str = "lints.toml";
const UNUSED: &str = "lint.unused-code.mode";
const LOOPS: &str = "lint.ask-in-loop.mode";
const FORM: &str = "lint.stored-form.mode";
/// The first lint off, the second one told, as [`ENTRIES`] has them.
const STANDS: [(&str, SwitchPosition); 2] =
    [(UNUSED, SwitchPosition::Off), (LOOPS, SwitchPosition::Told)];

impl Desk {
    /// The settings of a company with the entries `entries`.
    fn entries(&self, entries: &str) -> Build {
        let folder: PathBuf = self.tasks.root().join("build");
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join(Unreleased::FILE), entries).unwrap();
        Build::at(folder)
    }

    /// What `entries` say.
    fn unreleased(&self, entries: &str) -> Unreleased {
        Unreleased::of(&self.entries(entries)).unwrap().unwrap()
    }
}

/// How the switches stand in each of `files`.
fn switched(files: &[(&str, &[(&str, SwitchPosition)])]) -> Switched {
    let mut switched = Switched::default();
    for (file, switches) in files {
        let switches = switches.iter();
        let switches = switches.map(|(key, stands)| ((*key).to_owned(), *stands));
        switched.add(file, switches.collect());
    }
    switched
}

/// The first line that is printed of each of `features`.
fn heads<'a>(features: impl Iterator<Item = &'a Feature>) -> Vec<String> {
    let texts = features.map(ToString::to_string);
    texts
        .map(|text| text.lines().next().unwrap().to_owned())
        .collect()
}

/// Breaks: list what the entries say and not what the switches do; take a file that is not there for one that turns its
/// features on; list a trial among what is off; or drop one whose switch is on.
#[test]
fn a_feature_is_listed_as_long_as_its_switch_is_off() {
    let desk = Desk::new();
    let unreleased = desk.unreleased(ENTRIES);
    let listed = |switched: &Switched| {
        [heads(unreleased.off(switched)), heads(unreleased.tried())]
    };
    let unused = "- unused code: names code that nobody uses".to_owned();
    let rest = "- rest: gives a member an empty conversation".to_owned();
    let crashes = "- crashes: tells of a crash".to_owned();
    assert_eq!(
        listed(&switched(&[(LINTS, &STANDS)])),
        [vec![unused.clone(), rest], vec![crashes.clone()]]
    );
    let on = switched(&[
        (
            LINTS,
            &[(UNUSED, SwitchPosition::Told), (LOOPS, SwitchPosition::On)],
        ),
        ("fresh.toml", &[("rest", SwitchPosition::On)]),
    ]);
    assert_eq!(listed(&on), [vec![unused], vec![crashes]]);
}

/// Breaks: drop from the text why it is not on, what it needs, who turns it on or the end of a trial.
#[test]
fn an_entry_says_why_what_it_needs_and_who() {
    let desk = Desk::new();
    let unreleased = desk.unreleased(ENTRIES);
    assert_eq!(
        unreleased.tried().next().unwrap().to_string(),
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
    let build = desk.entries(&ENTRIES.replace("the notes are not tried", " "));
    let why = Unreleased::of(&build).unwrap_err().to_string();
    assert!(why.contains("it says nothing"), "{why}");
}

/// Breaks: keep silent of an entry whose switch is on, or of a switch that is off without one; ask an entry for a switch
/// that tells; call a trial's switch a fault, on or off; or refuse the entry of a file that is not there.
#[test]
fn an_entry_and_its_switch_say_the_same() {
    let desk = Desk::new();
    let unreleased = desk.unreleased(ENTRIES);
    let faults = |stands: &[(&str, SwitchPosition)]| {
        unreleased.faults(&switched(&[(LINTS, stands)]))
    };
    assert_eq!(faults(&STANDS), Vec::<String>::new());
    for tried in [SwitchPosition::Off, SwitchPosition::On] {
        let stands = [(UNUSED, SwitchPosition::Off), (LOOPS, tried)];
        assert_eq!(faults(&stands), Vec::<String>::new(), "{tried:?}");
    }
    let told = [STANDS[0], STANDS[1], (FORM, SwitchPosition::Told)];
    assert_eq!(faults(&told), Vec::<String>::new());
    assert_eq!(
        faults(&[
            (UNUSED, SwitchPosition::On),
            STANDS[1],
            (FORM, SwitchPosition::Off)
        ]),
        [
            "unused code is on, by `lint.unused-code.mode` of lints.toml: take its entry out",
            "`lint.stored-form.mode` of lints.toml is off, and no entry says why, what it needs and who turns it on",
        ]
    );
}

/// Breaks: refuse the entry of a switch that this program no longer has, which the version before asks for; keep silent of
/// it; list its feature as switched off; or take a switch that stands, or the file that is not there, for a gone one.
#[test]
fn an_entry_whose_switch_is_gone_is_told_and_no_fault() {
    let desk = Desk::new();
    let unreleased = desk.unreleased(ENTRIES);
    let without = switched(&[(LINTS, &[STANDS[1]])]);
    assert_eq!(unreleased.faults(&without), Vec::<String>::new());
    assert_eq!(
        unreleased.gone(&without),
        [
            "unused code: lints.toml has no switch `lint.unused-code.mode`: take its entry out once this version serves"
        ]
    );
    let rest = ["- rest: gives a member an empty conversation"];
    assert_eq!(heads(unreleased.off(&without)), rest);
    for with in [switched(&[(LINTS, &STANDS)]), switched(&[])] {
        assert_eq!(unreleased.gone(&with), Vec::<String>::new());
    }
}

/// Breaks: take the switch of one file for that of another with the same key; or name one that has its entry.
#[test]
fn a_switch_that_is_off_without_an_entry_is_named() {
    let desk = Desk::new();
    let unreleased = desk.unreleased(ENTRIES);
    let switched = switched(&[
        (LINTS, &STANDS),
        ("fresh.toml", &[("rest", SwitchPosition::Off)]),
        ("shell.toml", &[("rest", SwitchPosition::Off)]),
    ]);
    assert_eq!(unreleased.unsaid(&switched), ["`rest` of shell.toml"]);
}

/// Breaks: keep silent of an entry that nothing ends, or leave it out of what is off; or refuse a trial that no switch ends.
#[test]
fn an_entry_without_a_switch_has_a_last_day() {
    let desk = Desk::new();
    let entry = "[[feature]]\nname = \"a\"\ndoes = \"b\"\nwhy = \"c\"\nneeds = \"d\"\nby = \"e\"\n";
    let trial = "trial = { until = \"2026-12-20\", lead = \"ann\" }\n";
    let none = Switched::default();
    let unnamed = desk.unreleased(entry);
    assert_eq!(unnamed.off(&none).count(), 1);
    assert_eq!(
        unnamed.faults(&none),
        ["a names no switch, and no trial with a last day: nobody sees when it is on"]
    );
    let tried = desk.unreleased(&format!("{entry}{trial}"));
    assert_eq!(tried.faults(&none), Vec::<String>::new());
    assert_eq!((tried.off(&none).count(), tried.tried().count()), (0, 1));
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

/// Breaks: ask on the last day; ask again at each pass; keep silent of a trial that goes on until a later day; or write to a
/// lead who left.
#[test]
fn a_trial_past_its_end_asks_its_lead_once() {
    let desk = Desk::new();
    desk.hire("local_ann", "ann", "team-lead");
    desk.hire("local_bob", "bob", "developer");
    let build = desk.entries(ENTRIES);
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
    assert!(
        ask.text
            .contains("`lint.ask-in-loop.mode` of lints.toml: once that is on for good, take the entry out")
    );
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
    assert_eq!(asks[0].address, TEAM_LEAD, "bob leads nothing");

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
}
