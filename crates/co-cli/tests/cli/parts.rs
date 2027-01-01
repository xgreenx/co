//! The daemon's optional parts, each off without its settings file.

use std::{
    error::Error,
    fs,
    path::Path,
};

use co_cli::cmd::daemon::parts::{
    Parts,
    PartsOf,
    PartsRead,
};
use co_core::Build;
use co_fixtures::logs::Warnings;
use co_watch::diskspace::Room;

/// Each file with a thing the log says where it does not read.
const FILES: [(&str, &str); 8] = [
    (
        "alerts.toml",
        "the site alerts and the daily line do not run",
    ),
    ("budget.toml", "the weekly budget's pace is not told"),
    ("checks.toml", "the company's own checks do not run"),
    ("docker.toml", "nobody can hold Docker's machine"),
    ("issues.toml", "no watched issue is told"),
    ("runs.toml", "no main branch is watched"),
    ("runs.toml", "the run watch does not run"),
    ("watches.toml", "the company's own watches do not run"),
];

/// The small company leaves out every file of an optional part: its daemon logs no error at its start, and one line
/// names the parts that stay off with their files. Break: have one reader refuse a file that is not there.
#[test]
fn a_company_without_the_optional_files_starts_with_no_error() {
    let sample = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../sample/build");
    let (_, log) = Warnings::during(|| Parts::of(PartsOf::Rehearsal(Build::at(sample))));
    assert!(!log.contains("ERROR"), "{log}");
    let off: Vec<&str> = log.lines().filter(|line| line.contains("INFO")).collect();
    assert_eq!(off.len(), 1, "{log}");
    for (file, _) in FILES {
        assert!(off[0].contains(file), "{file}: {log}");
    }
}

/// A file that stands there and does not read is an error with its name, and is not among those that are missing.
/// Break: take every file that does not read for a missing one.
#[test]
fn an_optional_file_that_does_not_read_is_an_error() -> Result<(), Box<dyn Error>> {
    for (file, off) in FILES {
        let folder = tempfile::tempdir()?;
        fs::write(folder.path().join(file), "no = [toml")?;
        let (_, log) = Warnings::during(|| PartsRead::of(&Build::at(folder.path())));
        let told = |line: &&str| {
            line.contains("ERROR") && line.contains(off) && line.contains(file)
        };
        assert!(log.lines().any(|line| told(&line)), "{file}: {log}");
        let missing = log.lines().filter(|line| line.contains("INFO"));
        assert_eq!(
            missing.filter(|line| line.contains(file)).count(),
            0,
            "{file}: {log}"
        );
    }
    Ok(())
}

/// Break: read the App's files without a word, and nobody hears that no review request is told.
#[test]
fn a_company_with_an_app_hears_which_of_its_files_does_not_read()
-> Result<(), Box<dyn Error>> {
    let folder = tempfile::tempdir()?;
    let of = || {
        let build = Build::at(folder.path());
        Warnings::during(|| PartsRead::of(&build).with_app(&build))
    };
    for file in ["app.toml", "reviews.toml"] {
        fs::write(folder.path().join(file), "no = [toml")?;
        let (parts, log) = of();
        assert!(parts.app.is_none() && parts.reviews.is_none());
        let told = |line: &str| {
            line.contains("no review request is told") && line.contains(file)
        };
        assert!(log.lines().any(told), "{file}: {log}");
    }
    Ok(())
}

/// Watched issues need the model that sums them up. Break: leave the issues unwatched without a word.
#[test]
fn watched_issues_without_a_reader_are_an_error() -> Result<(), Box<dyn Error>> {
    let folder = tempfile::tempdir()?;
    fs::copy(
        Build::compiled().path().join("issues.toml"),
        folder.path().join("issues.toml"),
    )?;
    let (parts, log) = Warnings::during(|| PartsRead::of(&Build::at(folder.path())));
    assert!(parts.issues.is_none());
    let told = |line: &str| line.contains("ERROR") && line.contains("reader.toml");
    assert!(log.lines().any(told), "{log}");
    Ok(())
}

/// Breaks: have a day read without `[day]`; or start with a pattern that does not read, and a turn it names is read.
#[test]
fn days_are_read_where_the_settings_say_how() -> Result<(), Box<dyn Error>> {
    let folder = tempfile::tempdir()?;
    let model = "model = \"a-model\"\ndollars = 1.0\n[repositories]\n";
    let day = "[day]\nlast = \"2026-01-01\"\ndollars = 6.0\nfolder = \"days\"\n";
    let of = |text: String| -> Result<_, Box<dyn Error>> {
        fs::write(folder.path().join("reader.toml"), text)?;
        Ok(Warnings::during(|| {
            PartsRead::of(&Build::at(folder.path())).days
        }))
    };
    assert_eq!(of(model.to_owned())?.0, None);
    let (days, _) = of(format!("{model}{day}"))?;
    assert_eq!(days.map(|(model, _)| model).as_deref(), Some("a-model"));
    let (days, log) = of(format!("{model}{day}left_out = ['(']\n"))?;
    assert_eq!(days, None);
    let told = |line: &str| {
        line.contains("ERROR")
            && line.contains("no day is read")
            && line.contains("left_out")
    };
    assert!(log.lines().any(told), "{log}");
    Ok(())
}

/// A `[room]` that does not read leaves the disk watched by the default room, with an error the leads hear, and stops
/// no other duty. Break: stop the daemon's start at it.
#[test]
fn a_room_that_does_not_read_watches_the_disk_by_the_defaults()
-> Result<(), Box<dyn Error>> {
    let folder = tempfile::tempdir()?;
    fs::write(
        folder.path().join("checks.toml"),
        "[room]\nmarks_gb = [20, 40, 48, 54]\n",
    )?;
    let (parts, log) = Warnings::during(|| PartsRead::of(&Build::at(folder.path())));
    assert_eq!(parts.room, Room::default());
    let told = |line: &str| line.contains("ERROR") && line.contains("the default room");
    assert!(log.lines().any(told), "{log}");
    Ok(())
}
