//! The lints' names and `lints.toml`.

use std::{
    collections::HashSet,
    fs,
};

use co_core::{
    Build,
    SwitchPosition,
    Switches as _,
    UnreadFiles,
};
use co_lints::{
    Bounds,
    Edited,
    Find,
    Finds,
    Found,
    Gap,
    Lint,
    LintMode,
    LintName,
    LintRules,
    Linted,
    Origin,
};

fn rules(text: &str) -> Result<LintRules, String> {
    let folder = tempfile::tempdir().expect("a folder");
    fs::write(folder.path().join("lints.toml"), text).expect("the settings");
    LintRules::of(&Build::at(folder.path())).map_err(|error| error.to_string())
}

/// Breaks: give two lints one name, or one a name that no settings can hold.
#[test]
fn each_lint_has_a_name_of_its_own() {
    let mut names = HashSet::new();
    for lint in Lint::ALL {
        lint.name.parse::<LintName>().expect("a lint's name");
        assert!(
            names.insert(lint.name),
            "two lints are called {}",
            lint.name
        );
        assert!(
            !lint.compiled.is_empty() || !lint.reads.is_empty(),
            "{} reads no file",
            lint.name
        );
    }
}

/// Breaks: ask nobody where a company has no settings, or refuse something there; run a lint where nobody is asked; pass
/// over a name that no lint has; or take the words of the settings for nothing.
#[test]
fn the_settings_say_what_a_lint_does() {
    let none = tempfile::tempdir().expect("a folder");
    let none = LintRules::of(&Build::at(none.path())).expect("no settings");
    for started in [none, rules("").expect("they read")] {
        assert!(started.ask() && !started.hold());
        for lint in Lint::ALL {
            assert_eq!(started.mode(lint.name), lint.starts, "{}", lint.name);
            assert_ne!(lint.starts, LintMode::Refuse, "{}", lint.name);
        }
        assert_eq!(started.mode("of-a-later-version"), LintMode::Off);
    }

    let asks = "[lint.free-function]\nmode = \"ask\"\nquestion = \"Whose is it?\"\n";
    let asks = rules(asks).expect("they read");
    assert!(asks.hold());
    assert_eq!(asks.question("free-function"), Some("Whose is it?"));

    let off = Lint::ALL
        .iter()
        .map(|lint| format!("[lint.{}]\nmode = \"off\"\n", lint.name));
    let off = rules(&off.collect::<String>()).expect("they read");
    assert!(
        !off.ask()
            && off.by_text().is_empty()
            && !off.read("a.ts")
            && off.compiled().next().is_none()
    );

    let nobody = rules("asked = false\n[lint.free-function]\nmode = \"ask\"\n");
    let nobody = nobody.expect("they read");
    assert!(!nobody.ask() && !nobody.hold());
    for lint in Lint::ALL {
        assert_eq!(nobody.mode(lint.name), LintMode::Off, "{}", lint.name);
    }
    let unknown = rules("[lint.free-functions]\n").expect_err("no such lint");
    assert_eq!(unknown, "lints.toml: there is no lint free-functions");
    let ended = rules("[lint.stored-unprovable]\nmode = \"off\"\n");
    assert_eq!(
        ended
            .expect("an older version's lint")
            .mode("stored-unprovable"),
        LintMode::Off
    );
}

/// Breaks: keep a bound of the settings from the lints; take one at a lint that does not count by it, or one below which no
/// copy is known; or let `lines` move what `words` bounds.
#[test]
fn the_settings_bound_the_lints_that_count() {
    let usual = Bounds::default();
    assert_eq!((usual.lines, usual.words), (200, 50));
    let bounds = |text: &str| rules(text).map(|rules| rules.bounds());
    assert_eq!(bounds("[lint.copied-block]\nmode = \"ask\"\n"), Ok(usual));
    assert_eq!(
        bounds("[lint.growing-function]\nlines = 80\n"),
        Ok(Bounds { lines: 80, ..usual })
    );
    assert_eq!(
        bounds("[lint.copied-block]\nwords = 50\n"),
        Ok(Bounds { words: 50, ..usual })
    );
    assert_eq!(
        bounds("[lint.copied-block]\nwords = 120\n"),
        Ok(Bounds {
            words: 120,
            ..usual
        })
    );
    for (text, why) in [
        (
            "[lint.copied-block]\nwords = 49\n",
            "`words` of [lint.copied-block] is 49, and the least is 50",
        ),
        (
            "[lint.copied-block]\nlines = 80\n",
            "`lines` is a key of [lint.growing-function] alone, and it stands at [lint.copied-block]",
        ),
        (
            "[lint.nested-deep]\nwords = 80\n",
            "`words` is a key of [lint.copied-block] alone, and it stands at [lint.nested-deep]",
        ),
    ] {
        assert_eq!(bounds(text), Err(format!("lints.toml: {why}")), "{text}");
    }
}

/// Breaks: hand a lint a file of another language; or let one that can't read a file keep the finds of another back.
#[test]
fn a_lint_reads_its_own_files_and_keeps_no_other_back() {
    fn first(_: &Edited<'_>, _: Bounds) -> Result<Vec<Find>, String> {
        Ok(vec![Find {
            line: 1,
            key: "first".to_owned(),
            says: "the first line".to_owned(),
        }])
    }
    fn none(_: &Edited<'_>, _: Bounds) -> Result<Vec<Find>, String> {
        Err("line 1: no code".to_owned())
    }
    let lint = |name, finds: fn(&Edited<'_>, Bounds) -> _, reads| Lint {
        name,
        question: "Why?",
        starts: LintMode::Told,
        reads,
        compiled: &[],
        needs_types: false,
        finds: Finds::InFile(finds),
    };
    let lints = [
        lint("unread", none, &[".ts"]),
        lint("first", first, &[".ts"]),
        lint("elsewhere", first, &[".sol"]),
    ];
    let file = Edited {
        path: "src/a.ts",
        before: None,
        after: Some("let a;"),
        below: &[],
    };
    let (found, unread) = Lint::in_file(lints.iter(), Bounds::default(), &file);
    let found: Vec<String> = found
        .iter()
        .map(|found| format!("{} {found}", found.lint))
        .collect();
    assert_eq!(found, ["first src/a.ts:1: the first line"]);
    assert_eq!(unread.as_deref(), Some("line 1: no code"));
}

/// Breaks: take scripts or contracts for code that no compiler reads, or Rust for scripts.
#[test]
fn a_compiler_reads_rust_scripts_and_contracts_for_the_lints() {
    let reads = |path: &str| -> Vec<&str> {
        let lints = Lint::ALL.iter().filter(|lint| lint.reads_compiled(path));
        lints.map(|lint| lint.name).collect()
    };
    let scripts = [
        "branches-on-one-value",
        "flags-for-one-state",
        "loop-in-loop",
        "unused-code",
        "ask-in-loop",
    ];
    for path in ["src/a.ts", "page/b.tsx", "tool.mjs", "old.cjs"] {
        assert_eq!(reads(path), scripts, "{path}");
    }
    let rust = reads("src/a.rs");
    assert!(rust.contains(&"ask-in-loop") && !rust.contains(&"unused-code"));
    assert!(rust.contains(&"value-written-twice"));
    assert_eq!(
        reads("src/Gate.sol"),
        [
            "repeated-branches",
            "flags-for-one-state",
            "loop-in-loop",
            "value-written-twice",
            "unused-code",
            "copied-block",
            "contract-hole",
            "open-list-loop",
        ]
    );
    assert!(reads("notes.md").is_empty());
}

/// Breaks: say nothing of a language that no lint knows, or of one whose lints are off; take a text, settings, a picture or a
/// lock file for code; name every file; or say it where nobody is asked.
#[test]
fn code_that_no_lint_reads_is_counted_by_its_language() {
    let on = rules("").expect("they read");
    let read = ["src/a.rs", "app/b.ts", "src/Gate.sol"];
    let texts = [
        "README.md",
        "go.mod",
        "Cargo.lock",
        "a.toml",
        "b.json",
        "c.png",
        "LICENSE",
    ];
    assert_eq!(on.unread_code(read.into_iter().chain(texts)), None);
    let mixed = ["b.py", "z.go", "src/a.rs", "a.go", "README.md", "c.go"];
    assert_eq!(
        on.unread_code(mixed).as_deref(),
        Some(
            r#"no lint reads its code in Go (3 files), Python (1 file): "z.go", "a.go", "c.go" and 1 more"#
        )
    );
    let without = |gone: &dyn Fn(&Lint) -> bool| {
        let gone = Lint::ALL.iter().filter(|lint| gone(lint));
        let off = gone.map(|lint| format!("[lint.{}]\nmode = \"off\"\n", lint.name));
        rules(&off.collect::<String>()).expect("they read")
    };
    assert_eq!(without(&|_| true).unread_code(mixed), None);
    let off = without(&|lint| lint.reads("a.rs"));
    assert_eq!(
        off.unread_code(["a.rs"]).as_deref(),
        Some(r#"no lint reads its code in Rust (1 file): "a.rs""#)
    );
}

/// Break: refuse the sums of compilers that the settings of an earlier version hold.
#[test]
fn settings_of_an_earlier_version_read() {
    let sums =
        "[solc]\n\"0.8.33\" = [\"e3b0c442\"]\n[lint.unused-code]\nmode = \"off\"\n";
    let rules = rules(sums).expect("they read");
    assert_eq!(rules.mode("unused-code"), LintMode::Off);
}

/// Breaks: refuse settings that name a lint that is gone; run it; or tell nobody that its row does nothing.
#[test]
fn a_lint_that_is_gone_is_off_in_settings_that_name_it() {
    let gone = |rules: &LintRules| {
        let mut switches = rules.switches().into_iter();
        switches.find(|(key, _)| key == "lint.loosened-check.mode")
    };
    let named = rules("[lint.loosened-check]\nmode = \"ask\"\n").expect("they read");
    assert_eq!(named.mode("loosened-check"), LintMode::Off);
    assert!(!named.hold());
    let stands = gone(&named).map(|(_, stands)| stands);
    assert_eq!(stands, Some(SwitchPosition::Off));
    assert_eq!(gone(&rules("").expect("they read")), None);
}

/// Breaks: read a whole repository for a lint that is off, or for a change of files that no such lint reads.
#[test]
fn a_repository_is_read_for_the_lints_that_run_over_it() {
    let names = |rules: &LintRules, path: &str| {
        let lints = rules.over_tree(&[path]).lints.into_iter();
        lints
            .map(|lint| lint.as_str().to_owned())
            .collect::<Vec<_>>()
    };
    let started = rules("").expect("they read");
    // The compiler reads Rust.
    assert_eq!(names(&started, "a.rs"), [""; 0]);
    assert_eq!(
        names(&started, "a.sol"),
        ["copied-block", "untested-solidity"]
    );
    assert_eq!(names(&started, "a.md"), [""; 0]);
    let off = rules("[lint.copied-block]\nmode = \"off\"\n").expect("they read");
    assert_eq!(names(&off, "a.sol"), ["untested-solidity"]);
}

/// Breaks: hand a stranger's reviewer what is only told; or keep what refuses back.
#[test]
fn only_what_asks_or_refuses_is_held_against_a_request() {
    let said = |mode: &str| {
        let rules = rules(&format!("[lint.free-function]\nmode = \"{mode}\"\n"));
        let found = Linted {
            finds: vec![Found {
                lint: "free-function".parse().expect("a lint's name"),
                file: "a.rs".to_owned(),
                find: Find {
                    line: 1,
                    key: "fn next".to_owned(),
                    says: "fn next belongs on Row".to_owned(),
                },
            }],
            ..Linted::default()
        };
        found.held(&rules.expect("they read")).to_string()
    };
    for mode in ["ask", "refuse"] {
        assert_eq!(said(mode), "- a.rs:1: fn next belongs on Row\n", "{mode}");
    }
    for mode in ["off", "told"] {
        assert_eq!(said(mode), "", "{mode}");
    }
}

/// Breaks: let a lint that only tells keep a merge; tell of the wait before what the author mends; hold what a team lead let
/// pass; let that pass cover another file, another lint or a fault of the change; or tell one of two faults of the tool alone,
/// or some of their files; let a request go, one from outside too, for a fault of the commit before it; or take a file
/// for unread that only such a lint missed.
#[test]
fn only_a_lint_that_refuses_keeps_a_merge_by_what_it_did_not_read() {
    let modes = "[lint.nested-deep]\nmode = \"told\"\n[lint.free-function]\nmode = \"refuse\"\n\
                 [lint.unused-code]\nmode = \"refuse\"\n";
    let rules = rules(modes).expect("it reads");
    let name = |lint: &str| lint.parse::<LintName>().expect("a lint's name");
    let waits = || Gap::NotYet("its build waits".to_owned());
    let tool = || Gap::Tool("no such crate".to_owned());
    let nothing = UnreadFiles::default();
    let mut linted = Linted::default();
    linted.miss(name("nested-deep"), "a.rs", waits());
    assert_eq!(linted.stops(&rules, &nothing), None, "it only tells");
    linted.miss(name("free-function"), "b.rs", waits());
    let stop = linted.stops(&rules, &nothing);
    assert!(matches!(stop, Some(Gap::NotYet(_))), "{stop:?}");

    let mut linted = Linted::default();
    linted.miss(name("free-function"), "a.rs", tool());
    let passed = linted.unread_by_tool(&rules);
    let mut told = linted.clone();
    told.miss(name("nested-deep"), "z.rs", tool());
    assert_eq!(told.unread_by_tool(&rules), passed, "it only tells");
    assert!(matches!(linted.stops(&rules, &nothing), Some(Gap::Tool(_))));
    assert_eq!(linted.stops(&rules, &passed), None);
    for (lint, file) in [("free-function", "b.rs"), ("unused-code", "a.rs")] {
        let mut other = linted.clone();
        other.miss(name(lint), file, tool());
        let stop = other.stops(&rules, &passed);
        assert!(matches!(stop, Some(Gap::Tool(_))), "{lint} at {file}");
    }
    let mut both = linted.clone();
    for file in ["b.ts", "c.ts", "d.ts", "e.ts", "f.ts", "g.ts"] {
        both.miss(
            name("free-function"),
            file,
            Gap::Tool("no compiler".to_owned()),
        );
    }
    let Some(Gap::Tool(why)) = both.stops(&rules, &nothing) else {
        panic!("the tool keeps them")
    };
    for part in ["`a.rs`: no such crate", "`b.ts`", "`g.ts`: no compiler"] {
        assert!(why.contains(part), "{part}: {why}");
    }
    let mut before = linted.clone();
    let base = Gap::Base("the commit before does not compile".to_owned());
    before.miss(name("free-function"), "c.rs", base);
    // A stranger chooses the commit that they branch from.
    for origin in [Origin::Ours, Origin::Outside] {
        before.origin = origin;
        let Some(Gap::Tool(why)) = before.stops(&rules, &nothing) else {
            panic!("the tool keeps it")
        };
        for part in ["`a.rs`: no such crate", "`c.rs`: the commit before"] {
            assert!(why.contains(part), "{part}: {why}");
        }
        let stop = before.stops(&rules, &passed);
        assert!(matches!(stop, Some(Gap::Base(_))), "{stop:?}");
        assert_eq!(before.stops(&rules, &before.unread_by_tool(&rules)), None);
    }
    linted.miss(
        name("free-function"),
        "a.rs",
        Gap::Author("no `Row`".to_owned()),
    );
    let Some(Gap::Author(why)) = linted.stops(&rules, &passed) else {
        panic!("its author mends it")
    };
    assert!(why.contains("`a.rs`: no `Row`"), "{why}");
}
