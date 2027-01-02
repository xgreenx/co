//! The checks that a repository keeps: how they are read, and what their answers hold back and tell.

use std::{
    error::Error,
    fs,
};

use co_core::{
    Build,
    attached::Sum,
};
use co_lints::{
    Gap,
    Kept,
    KeptAnswer,
    KeptPlace,
    KeptRules,
    KeptSaid,
    KeptStands,
    LintMode,
    Origin,
    PlaceIn,
    RepoChecks,
};
use tempfile::TempDir;

type Outcome<T = ()> = Result<T, Box<dyn Error>>;

const REPO: &str = "acme/station";
const LINK: &str = "https://github.com/acme/station/pull/7";
const MUST: &str = "check it stops once\nfind  call of stop\nmust  in main\n";

/// A build folder with the strengths `strength` and, for the station, a file for each of `files`.
fn build(strength: &str, files: &[(&str, &str)]) -> Outcome<(TempDir, Build)> {
    let folder = tempfile::tempdir()?;
    let of_repo = folder.path().join("intents").join(REPO);
    fs::create_dir_all(&of_repo)?;
    fs::write(folder.path().join(KeptRules::FILE), strength)?;
    for (name, text) in files {
        fs::write(of_repo.join(name), text)?;
    }
    let build = Build::at(folder.path());
    Ok((folder, build))
}

/// A kept check's file.
fn file() -> String {
    format!("because {LINK}\nsaid no at 0a1b2c3 src/main.rs:4\n{MUST}")
}

/// What the station keeps.
fn station(strength: &str, files: &[(&str, &str)]) -> Outcome<RepoChecks> {
    let (_folder, build) = build(strength, files)?;
    let rules = KeptRules::of(&build)?;
    Ok(rules.of_repo(&REPO.parse()?).cloned().unwrap_or_default())
}

trait Names {
    /// Each check that runs, with its strength.
    fn names(&self) -> Vec<(&str, LintMode)>;
}

impl Names for RepoChecks {
    fn names(&self) -> Vec<(&str, LintMode)> {
        let checks = self.checks.iter();
        checks
            .map(|check| (check.name.as_str(), check.strength))
            .collect()
    }
}

/// Breaks: leave out a check without an entry, or have it ask; run one that is off; run the weaker ones first; or count the
/// lines of a check from below the two that say where it comes from.
#[test]
fn a_check_has_the_strength_of_its_entry() -> Outcome {
    let file = file();
    let strength =
        "[\"acme/station\"]\nasks = \"ask\"\nholds = \"refuse\"\nrests = \"off\"\n";
    let of = station(
        strength,
        &[
            ("asks.txt", &file),
            ("holds.txt", &file),
            ("rests.txt", &file),
            ("tells.txt", &file),
            ("groups.txt", "group stops\n  stop\n"),
            ("readme.md", "no check"),
        ],
    )?;
    assert_eq!(
        of.names(),
        [
            ("holds", LintMode::Refuse),
            ("asks", LintMode::Ask),
            ("tells", LintMode::Told),
        ]
    );
    let check = of.check("holds").ok_or("the check")?;
    assert_eq!(check.because, LINK);
    assert_eq!(check.said_no_at, "0a1b2c3 src/main.rs:4");
    assert_eq!(check.text, format!("\n\n{MUST}"));
    assert_eq!(of.groups, "group stops\n  stop\n");
    assert!(of.told().is_empty(), "{:?}", of.told());
    Ok(())
}

/// Breaks: end with an error for one file or one entry that is wrong, and so run none of the others; or say nothing of it.
#[test]
fn what_is_no_check_is_told_and_the_others_run() -> Outcome {
    let file = file();
    let (_, no_fault) = file.split_once('\n').ok_or("a line")?;
    let no_place = format!("because {LINK}\n{MUST}");
    let of = station(
        "[\"acme/station\"]\ngone = \"ask\"\n",
        &[
            ("good.txt", &file),
            ("free-function.txt", &file),
            ("no-fault.txt", no_fault),
            ("no-place.txt", &no_place),
            ("No-Name.txt", &file),
        ],
    )?;
    assert_eq!(of.names(), [("good", LintMode::Told)]);
    let told = of.told();
    assert_eq!(told.len(), 5, "{told:?}");
    for (name, why) in [
        ("free-function.txt", "a lint has its name"),
        ("no-fault.txt", "its first line is `because"),
        ("no-place.txt", "its second line is `said no at"),
        ("No-Name.txt", "lower-case words"),
        ("\"gone\"", "there is no file of it"),
    ] {
        assert!(
            told.iter()
                .any(|line| line.contains(name) && line.contains(why)),
            "{name}: {told:?}"
        );
    }
    Ok(())
}

/// Breaks: make facts for a repository whose checks are all off, or none for one that has a check; or take settings that do
/// not read for none.
#[test]
fn a_repository_with_a_check_is_named() -> Outcome {
    let file = file();
    for (strength, kept) in [("", 1), ("[\"acme/station\"]\none = \"off\"\n", 0)] {
        let (_folder, build) = build(strength, &[("one.txt", &file)])?;
        assert_eq!(KeptRules::of(&build)?.repos().count(), kept, "{strength}");
    }
    let (_folder, build) = build("[\"acme/station\"]\none = \"loud\"\n", &[])?;
    assert!(KeptRules::of(&build).is_err());
    let none = tempfile::tempdir()?;
    assert_eq!(
        KeptRules::of(&Build::at(none.path()))?,
        KeptRules::default()
    );
    Ok(())
}

/// Breaks: post a check's name, its words, its fault or where it said no, or what a place says; or leave out that some did not
/// look.
#[test]
fn a_public_text_holds_the_place_and_a_question_alone() -> Outcome {
    let file = file();
    let of = station("", &[("stops-once.txt", &file), ("warm-first.txt", &file)])?;
    let place = |line: usize, asked: bool| KeptPlace {
        at: PlaceIn {
            file: "src/main.rs".to_owned(),
            function: "station::start".to_owned(),
            text: "stop();".to_owned(),
            nth: line,
        },
        line,
        stands: KeptStands::No,
        asked,
        why: "the guard is missing".to_owned(),
    };
    let places = vec![place(4, true), place(9, false)];
    let gap = Gap::Tool("the facts of `start` are gone".to_owned());
    let kept = Kept {
        origin: Origin::Outside,
        checks: vec![
            KeptAnswer {
                name: "stops-once".parse()?,
                sum: Sum::of("one"),
                said: KeptSaid::Looked(places),
            },
            KeptAnswer {
                name: "warm-first".parse()?,
                sum: Sum::of("other"),
                said: KeptSaid::Not(gap),
            },
        ],
        told: vec!["build/intents: no file".to_owned()],
    };
    assert_eq!(
        kept.to_post().as_deref(),
        Some(
            "- src/main.rs:4: is this right as it stands?\n\
             - 1 of the repository's own checks did not look at this change\n"
        )
    );
    let ours = kept.asks(&of, |_| true).ok_or("a line")?;
    for said in ["stops-once", "the guard is missing", LINK, "src/main.rs:4"] {
        assert!(ours.contains(said), "{said}: {ours}");
    }
    assert!(!ours.contains("src/main.rs:9"), "{ours}");
    Ok(())
}

/// Breaks: hold a draft by a check that tells or asks; hold one for what its author can't mend; or call a head that the change
/// broke one that waits for its build.
#[test]
fn a_draft_waits_for_a_refusing_check_that_did_not_look() -> Outcome {
    let file = file();
    let gaps = [
        (Gap::NotYet("later".to_owned()), true),
        (Gap::Author("no `stop`".to_owned()), true),
        (Gap::Base("no facts".to_owned()), false),
        (Gap::Tool("the time is over".to_owned()), false),
    ];
    for strength in ["told", "ask", "refuse"] {
        let of = station(
            &format!("[\"acme/station\"]\none = \"{strength}\"\n"),
            &[("one.txt", &file)],
        )?;
        for (gap, holds) in &gaps {
            let kept = Kept::none_of(&of, Origin::Ours, gap);
            let stops = kept.stops(&of);
            assert_eq!(
                stops.is_some(),
                strength == "refuse" && *holds,
                "{strength}, {gap:?}: {stops:?}"
            );
            if let Some(stops) = stops {
                assert_eq!(
                    std::mem::discriminant(&stops),
                    std::mem::discriminant(gap),
                    "{stops:?}"
                );
            }
        }
    }
    Ok(())
}
