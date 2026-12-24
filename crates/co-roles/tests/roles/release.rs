//! `co roles release` against a task store. Who still holds a task keeps its pin and its
//! work folder.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;

use co_fixtures::github::Repo;
use co_fixtures::tasks::{session, step};
use co_roles::roles::{Members, WorkError};
use co_store::task::Step;

use super::fixture::Outcome;
use super::pinned::Pinned;
use super::staffed::{MANAGER, Staffed};

/// A company whose pin `dev-9` and one task keep, a store, and `dev-9`'s work folder.
struct Held {
    company: Pinned,
    staffed: Staffed,
    pin: String,
}

impl Held {
    fn open() -> Outcome<Held> {
        let company = Pinned::open()?;
        fs::create_dir_all(company.tmp().join("work/dev-9"))?;
        let pin = company.commit_company("cards")?;
        for task in ["dev-9", "T-0900"] {
            company.checkout().keep(&pin, task)?;
        }
        Ok(Held {
            company,
            staffed: Staffed::open(),
            pin,
        })
    }

    /// The work folders' parent.
    fn work(&self) -> PathBuf {
        self.company.tmp().join("work")
    }

    /// A new open task whose developer is `member`, named `name`; its id.
    fn task(&self, member: &str, name: &str) -> Outcome<String> {
        let task = self.staffed.task();
        self.staffed.assign(&task, "developer", member, name)?;
        Ok(task)
    }

    /// `co roles release` with `--task` and `--work` as given.
    fn release(&self, task: Option<&str>, name: Option<&str>) -> Result<Option<PathBuf>, WorkError> {
        let catalog = self.company.catalog().map_err(|e| WorkError::Held(e.to_string()))?;
        let members = Members {
            store: self.staffed.folder.store(),
            catalog: &catalog,
        };
        members.release(&self.company.root, task, name, &self.work())
    }

    /// Why the release is refused.
    fn refused(&self, task: Option<&str>, name: Option<&str>) -> Outcome<String> {
        match self.release(task, name) {
            Ok(removed) => Err(format!("released {task:?} {name:?}: {removed:?}").into()),
            Err(e) => Ok(e.to_string()),
        }
    }

    /// Fails unless the keep list holds the pin for `dev-9` and that task alone.
    fn kept(&self) -> Outcome {
        let kept: Vec<(String, Vec<String>)> = self.company.checkout().kept()?.into_iter().collect();
        assert_eq!(
            kept,
            [(self.pin.clone(), vec!["dev-9".to_owned(), "T-0900".to_owned()])]
        );
        Ok(())
    }
}

#[test]
fn a_member_of_another_open_task_keeps_pin_and_folder() -> Outcome {
    let held = Held::open()?;
    let mine = held.task("local_9", "dev-9")?;
    let other = held.task("local_9", "dev-9")?;
    for (task, name) in [
        (Some(mine.as_str()), Some("dev-9")),
        (Some("dev-9"), None),
        (None, Some("dev-9")),
    ] {
        let refused = held.refused(task, name)?;
        assert!(
            refused.contains("dev-9 holds open tasks: "),
            "{task:?} {name:?}: {refused}"
        );
        assert!(refused.contains(&other), "{task:?} {name:?}: {refused}");
    }
    held.kept()?;
    assert!(held.work().join("dev-9").exists());
    Ok(())
}

#[test]
fn a_standing_members_session_holds_a_task_under_another_name() -> Outcome {
    let held = Held::open()?;
    held.staffed.hire("developer", "local_9", "dev-9")?;
    let task = held.task("local_9", "its first name")?;
    let refused = held.refused(None, Some("dev-9"))?;
    assert!(
        refused.contains(&format!("dev-9 holds open tasks: {task}")),
        "{refused}"
    );
    Ok(())
}

#[test]
fn the_task_named_is_no_other_and_each_flag_drops_its_own() -> Outcome {
    let held = Held::open()?;
    let task = held.task("local_9", "dev-9")?;
    held.company.checkout().keep(&held.pin, &task)?;
    assert_eq!(held.release(Some(&task), None)?, None);
    held.kept()?;
    assert!(held.work().join("dev-9").exists());
    assert_eq!(
        held.release(Some(&task), Some("dev-9"))?,
        Some(held.work().join("dev-9"))
    );
    held.kept()?;
    assert!(
        !held.work().join("dev-9").exists(),
        "the folder goes, the session's pin stays"
    );
    Ok(())
}

#[test]
fn unsaved_work_keeps_the_pin_too() -> Outcome {
    let held = Held::open()?;
    let folder = held.work().join("dev-9");
    folder.init("main");
    fs::write(folder.join("notes"), "untracked")?;
    let refused = held.refused(Some("dev-9"), Some("dev-9"))?;
    assert!(refused.contains("untracked"), "{refused}");
    held.kept()
}

#[test]
fn an_unreadable_log_that_names_the_member_refuses() -> Outcome {
    let held = Held::open()?;
    let task = held.task("local_9", "dev-9")?;
    let log = held.staffed.folder.root().join(&task).join("events.jsonl");
    OpenOptions::new()
        .append(true)
        .open(log)?
        .write_all(b"{\"v\": 99}\n\xff\n")?;
    assert!(held.release(None, Some("dev-9")).is_err());
    assert_eq!(held.release(Some("review-5"), None)?, None);
    Ok(())
}

#[test]
fn a_closed_task_holds_nobody() -> Outcome {
    let held = Held::open()?;
    let task = held.task("local_9", "dev-9")?;
    let done = step(Step::Done, "stopped: for the test");
    held.staffed.folder.append(&task, &session(MANAGER), done, None)?;
    assert_eq!(held.release(None, Some("dev-9"))?, Some(held.work().join("dev-9")));
    Ok(())
}

/// Break: take a log that cannot be read for one that does not name the member.
#[test]
fn a_task_whose_log_it_cannot_read_holds_everybody() -> Outcome {
    let held = Held::open()?;
    let task = held.task("local_9", "dev-9")?;
    let log = held.staffed.folder.root().join(&task).join("events.jsonl");
    fs::set_permissions(&log, fs::Permissions::from_mode(0o000))?;
    let refused = held.refused(None, Some("dev-9"));
    fs::set_permissions(&log, fs::Permissions::from_mode(0o600))?;
    let refused = refused?;
    assert!(
        refused.contains(&task) && refused.contains("Permission denied"),
        "{refused}"
    );
    assert!(held.work().join("dev-9").exists());
    Ok(())
}
