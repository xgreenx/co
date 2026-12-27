//! When a line came into a task's file: its first commit on the tasks branch, else the file's last change. The board
//! shows by it how long each question has waited.

use std::{
    error::Error,
    fs::{
        self,
        File,
    },
    path::Path,
};

use co_fixtures::{
    Suite,
    store::{
        GitStore,
        command,
    },
};
use co_store::{
    store::Store,
    task::TaskFile,
};
use jiff::Timestamp;

type Outcome = Result<(), Box<dyn Error>>;

const FILE: &str = "T-0001/questions.md";
/// A question's row, which starts as a list item does.
const ASKED: &str = "- **Which lock?** the store's or the task's";
const LATER: &str = "- **Which file?** questions.md";

/// What the tests commit to a store.
trait Questions {
    /// `text` written to the store's questions file and committed at `date`, in the committer's offset `date` gives.
    fn ask(&self, text: &str, date: &str) -> Outcome;
}

impl Questions for GitStore {
    fn ask(&self, text: &str, date: &str) -> Outcome {
        fs::create_dir_all(self.root().join("T-0001"))?;
        fs::write(self.root().join(FILE), text)?;
        for args in [vec!["add", FILE], vec!["commit", "-q", "-m", "questions"]] {
            let done = command(self.root())
                .args(&args)
                .env("GIT_COMMITTER_DATE", date)
                .output()?;
            assert!(
                done.status.success(),
                "git {args:?}: {}",
                String::from_utf8_lossy(&done.stderr)
            );
        }
        Ok(())
    }
}

/// The file's last change set to `at`.
fn touch(path: &Path, at: &str) -> Outcome {
    let at: Timestamp = at.parse()?;
    File::options()
        .write(true)
        .open(path)?
        .set_modified(at.into())?;
    Ok(())
}

/// test_needs's questions: a line's time is its first commit, though later commits keep it and add others.
#[test]
fn a_line_is_as_old_as_its_first_commit() -> Outcome {
    let store = GitStore::open();
    store.ask(&format!("{ASKED}\n"), "2026-12-01T10:00:00+00:00")?;
    store.ask(&format!("{ASKED}\n{LATER}\n"), "2026-12-05T08:30:00+02:00")?;
    let store_ = store.store();
    assert_eq!(
        store_.line_added("T-0001", TaskFile::Questions, ASKED)?,
        "2026-12-01T10:00:00Z".parse()?
    );
    assert_eq!(
        store_.line_added("T-0001", TaskFile::Questions, LATER)?,
        "2026-12-05T06:30:00Z".parse()?
    );
    Ok(())
}

/// A line no commit holds yet is as old as the file's last change.
#[test]
fn a_line_no_commit_holds_is_as_old_as_the_files_last_change() -> Outcome {
    let store = GitStore::open();
    store.ask(&format!("{ASKED}\n"), "2026-12-01T10:00:00+00:00")?;
    fs::write(store.root().join(FILE), format!("{ASKED}\n{LATER}\n"))?;
    touch(&store.root().join(FILE), "2026-12-09T12:00:00Z")?;
    assert_eq!(
        store
            .store()
            .line_added("T-0001", TaskFile::Questions, LATER)?,
        "2026-12-09T12:00:00Z".parse()?
    );
    Ok(())
}

/// git is asked once for a line that a commit holds. Breaks: ask it each time, which fails here once its history is gone;
/// or keep the time of a line that no commit holds yet.
#[test]
fn the_first_commit_of_a_line_is_asked_for_once() -> Outcome {
    let store = GitStore::open();
    store.ask(&format!("{ASKED}\n"), "2026-12-01T10:00:00+00:00")?;
    fs::write(store.root().join(FILE), format!("{ASKED}\n{LATER}\n"))?;
    touch(&store.root().join(FILE), "2026-12-09T12:00:00Z")?;
    let store_ = store.store();
    let added = |line| store_.line_added("T-0001", TaskFile::Questions, line);
    assert_eq!(added(LATER)?, "2026-12-09T12:00:00Z".parse()?);
    store.ask(&format!("{ASKED}\n{LATER}\n"), "2026-12-10T08:00:00+00:00")?;
    let told = (added(ASKED)?, added(LATER)?);
    assert_eq!(told.1, "2026-12-10T08:00:00Z".parse()?);
    fs::rename(store.root().join(".git"), store.root().join("gone"))?;
    assert_eq!((added(ASKED)?, added(LATER)?), told);
    Ok(())
}

/// A store without git dates each line by the file's last change.
#[test]
fn a_store_without_git_dates_a_line_by_the_files_last_change() -> Outcome {
    let suite = Suite::open()?;
    let root = suite.root().join("tasks");
    fs::create_dir_all(root.join("T-0001"))?;
    fs::write(root.join(FILE), format!("{ASKED}\n"))?;
    touch(&root.join(FILE), "2026-12-09T12:00:00.250Z")?;
    let added = Store::folder(root).line_added("T-0001", TaskFile::Questions, ASKED)?;
    assert_eq!(added, "2026-12-09T12:00:00.250Z".parse()?);
    Ok(())
}

/// A file that is not there is an error naming it.
#[test]
fn a_missing_file_is_an_error_naming_it() -> Outcome {
    let suite = Suite::open()?;
    let missing = Store::folder(suite.root().join("tasks")).line_added(
        "T-0001",
        TaskFile::Questions,
        ASKED,
    );
    let said = missing.map_err(|e| e.to_string()).err().unwrap_or_default();
    assert!(said.contains("T-0001/questions.md"), "{said}");
    Ok(())
}

/// Each line of a file is as old as the last commit that wrote it; one no commit holds, as the file's last change.
/// Break: give a line the commit of the one before it, or this moment to one that no commit holds.
#[test]
fn a_line_was_written_when_its_last_commit_wrote_it() -> Outcome {
    let store = GitStore::open();
    store.ask(&format!("{ASKED}\n{LATER}\n"), "2026-12-01T10:00:00+00:00")?;
    let changed = format!("{LATER} now");
    store.ask(
        &format!("{ASKED}\n  {changed}\n"),
        "2026-12-05T08:30:00+02:00",
    )?;
    let new = "- **Which one?**";
    fs::write(
        store.root().join(FILE),
        format!("{ASKED}\n  {changed}\n{new}\n"),
    )?;
    touch(&store.root().join(FILE), "2026-12-09T12:00:00Z")?;

    let lines = store.store().lines_written("T-0001", TaskFile::Questions)?;

    let written = [
        (ASKED, "2026-12-01T10:00:00Z"),
        (&changed, "2026-12-05T06:30:00Z"),
        (new, "2026-12-09T12:00:00Z"),
    ];
    for (line, at) in written {
        assert_eq!(lines.get(line), Some(&at.parse()?), "{line}");
    }
    assert_eq!(lines.len(), 3);
    Ok(())
}

/// Each line of a file that no commit holds yet is as old as the file's last change. Break: ask git alone.
#[test]
fn a_line_of_a_file_no_commit_holds_was_written_at_its_last_change() -> Outcome {
    let store = GitStore::open();
    store.ask(&format!("{ASKED}\n"), "2026-12-01T10:00:00+00:00")?;
    let plan = store.root().join("T-0001/plan.md");
    fs::write(&plan, format!("{LATER}\n"))?;
    touch(&plan, "2026-12-09T12:00:00Z")?;

    let lines = store.store().lines_written("T-0001", TaskFile::Plan)?;

    assert_eq!(lines.get(LATER), Some(&"2026-12-09T12:00:00Z".parse()?));
    assert_eq!(lines.len(), 1);
    Ok(())
}
