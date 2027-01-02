//! The set of settings that a service takes anew.

use std::{
    error::Error,
    fs,
    sync::Arc,
};

use co_core::Build;
use co_fixtures::tasks::TaskFolder;
use co_store::settings::{
    Settings,
    SettingsSet,
};
use tempfile::TempDir;

type Outcome = Result<(), Box<dyn Error>>;

/// A company's settings, which the test may change.
struct Company {
    folder: TempDir,
    whole: TaskFolder,
}

impl Company {
    fn open() -> Result<Company, Box<dyn Error>> {
        let company = Company {
            folder: TempDir::new()?,
            whole: TaskFolder::open(),
        };
        for name in [
            "approvals.toml",
            "limits.toml",
            "roles.toml",
            "routing.toml",
        ] {
            company.write(name, &company.whole.build().text(name)?)?;
        }
        Ok(company)
    }

    fn build(&self) -> Build {
        Build::at(self.folder.path())
    }

    fn write(&self, name: &str, text: &str) -> Outcome {
        Ok(fs::write(self.folder.path().join(name), text)?)
    }
}

/// Breaks, each in turn: give each clone a set of its own, or let the set read its files from the disk.
#[test]
fn each_part_goes_by_the_set_taken_last_and_a_turn_by_the_one_it_began_with() -> Outcome {
    let company = Company::open()?;
    let settings = Settings::of(&company.build())?;
    let part = settings.clone();
    let turn = part.now();

    company.write("limits.toml", "")?;
    assert!(Arc::ptr_eq(&turn, &part.now()), "nobody took the new one");
    assert_eq!(turn.build.limits()?, turn.limits);

    assert_eq!(
        settings.take(SettingsSet::of(&company.build())?)?,
        ["limits.toml"]
    );

    assert_ne!(part.now().limits, turn.limits);
    assert_eq!(turn.build.limits()?, turn.limits, "a turn that goes on");
    Ok(())
}

/// Break: take each file that reads, and the good routing counts beside the approvals of before.
#[test]
fn one_file_that_does_not_read_leaves_the_whole_set_as_it_was() -> Outcome {
    let company = Company::open()?;
    let settings = Settings::of(&company.build())?;
    let before = settings.now();
    company.write("limits.toml", "")?;
    company.write("approvals.toml", "[half")?;

    let refused = SettingsSet::of(&company.build()).map(drop);

    let refused = refused.map_err(|e| e.to_string());
    assert!(refused.is_err_and(|e| e.starts_with("approvals.toml does not parse")));
    assert!(Arc::ptr_eq(&before, &settings.now()));

    company.write(
        "approvals.toml",
        &company.whole.build().text("approvals.toml")?,
    )?;
    let taken = settings.take(SettingsSet::of(&company.build())?)?;
    assert_eq!(taken, ["limits.toml"]);
    assert_eq!(
        settings.take(SettingsSet::of(&company.build())?)?,
        Vec::<&str>::new()
    );
    assert_ne!(settings.now().limits, before.limits);
    Ok(())
}

/// `notes.toml` names the tasks whose texts stay with their members, and a company may do without it. Breaks: refuse a set without the
/// file; or miss it once it comes or goes alone, and a large row of a closed task is sent to a design that is refused.
#[test]
fn a_task_that_is_closed_while_the_service_runs_is_seen() -> Outcome {
    const PATHS: &str = "[[review.path]]";
    let company = Company::open()?;
    let routing = company.whole.build().text("routing.toml")?;
    let designs =
        "repo = \"acme/designs\"\nglobs = [\"designs/**\"]\nimportance = \"security\"";
    let routing = routing.replacen(PATHS, &format!("{PATHS}\n{designs}\n\n{PATHS}"), 1);
    company.write("routing.toml", &routing)?;
    let settings = Settings::of(&company.build())?;
    assert!(settings.now().limits.designs_first);
    let waits = || settings.now().limits.designs_first_in("T-0001");
    let takes = || settings.take(SettingsSet::of(&company.build())?);
    assert_eq!(takes()?, [""; 0]);
    assert!(waits());

    let turn = settings.now();
    let closed = "task = \"\"\nclosed = [\"T-0001\"]\n";
    company.write("notes.toml", closed)?;
    assert_eq!(takes()?, ["notes.toml"]);
    assert!(
        turn.limits.designs_first_in("T-0001"),
        "a turn that goes on"
    );
    assert!(!waits());

    fs::remove_file(company.folder.path().join("notes.toml"))?;
    assert_eq!(takes()?, ["notes.toml"]);
    assert!(waits());
    Ok(())
}
