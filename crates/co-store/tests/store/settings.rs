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
