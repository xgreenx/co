//! When a line came into a task's file: its first commit on the tasks branch, else the file's last change. The board
//! shows by it how long each question has waited.

use std::error::Error;
use std::fs::{self, File};
use std::path::{Path, PathBuf};

use co_core::{Assigned, Body, Created, Event, Message, PrLinked};
use co_fixtures::Suite;
use co_fixtures::store::{GitStore, command};
use co_store::store::Store;
use co_store::task::{TaskFile, Tasks};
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
    File::options().write(true).open(path)?.set_modified(at.into())?;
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
        store.store().line_added("T-0001", TaskFile::Questions, LATER)?,
        "2026-12-09T12:00:00Z".parse()?
    );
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
    let missing = Store::folder(suite.root().join("tasks")).line_added("T-0001", TaskFile::Questions, ASKED);
    let said = missing.map_err(|e| e.to_string()).err().unwrap_or_default();
    assert!(said.contains("T-0001/questions.md"), "{said}");
    Ok(())
}

const URL: &str = "https://github.com/ada/company/pull/9";

/// A plain folder store holding one task: created, a developer assigned, PR 9 linked, and three messages on it.
struct Thread {
    store: Store,
    root: PathBuf,
    _suite: Suite,
}

impl Thread {
    fn open() -> Result<Thread, Box<dyn Error>> {
        let suite = Suite::open()?;
        let root = suite.root().join("tasks");
        fs::create_dir_all(root.join("T-0001").join("threads"))?;
        let said = |sha: &str| -> Body {
            Message {
                subject: URL.into(),
                sha: sha.into(),
                role: "developer".into(),
                required: Vec::new(),
                name: String::new(),
            }
            .into()
        };
        let created = Created {
            title: "Thread".into(),
            repos: vec!["ada/company".into()],
        };
        let assigned = Assigned {
            role: "developer".into(),
            member: "local_dev".into(),
            name: "dev-1".into(),
            repo: None,
            reviews: String::new(),
        };
        let linked = PrLinked {
            url: URL.into(),
            author: String::new(),
        };
        let bodies: [(&str, &str, Body); 6] = [
            ("10:00", "local_manager", created.into()),
            ("10:00", "local_manager", assigned.into()),
            ("10:01", "local_dev", linked.into()),
            ("10:02", "local_dev", said("aaaaaaaaaaaaaaaaaaaa")),
            ("10:03", "local_dev", said("bbbbbbbbbbbbbbbbbbbb")),
            ("10:04", "local_dev", said("cccccccccccccccccccc")),
        ];
        let mut log = String::new();
        for (time, session, body) in bodies {
            let event = Event {
                at: format!("2026-12-17T{time}:00+00:00").parse()?,
                session: session.into(),
                body,
            };
            log.push_str(&event.to_json()?);
            log.push('\n');
        }
        fs::write(root.join("T-0001").join("events.jsonl"), log)?;
        Ok(Thread {
            store: Store::folder(&root),
            root,
            _suite: suite,
        })
    }

    /// The headings of PR 9's thread, first to last.
    fn headings(&self) -> Result<Vec<String>, Box<dyn Error>> {
        let task = self.store.load("T-0001")?;
        Ok(task.thread(URL).iter().map(|entry| task.heading(entry)).collect())
    }

    fn entries(&self) -> Result<Vec<String>, Box<dyn Error>> {
        Ok(self.store.entries(&self.store.load("T-0001")?, URL)?)
    }
}

/// test_task's thread reads: an entry runs from its own heading to the next one found, so a `## ` line inside a
/// text starts none, and a heading the file lacks is its entry alone.
#[test]
fn an_entry_runs_from_its_own_heading_to_the_next_one_found() -> Outcome {
    let thread = Thread::open()?;
    let [first, second, third] = <[String; 3]>::try_from(thread.headings()?).map_err(|h| format!("{h:?}"))?;
    assert_eq!(
        first,
        "## 2026-12-17T10:02:00+00:00 · developer (dev-1) at aaaaaaaaaaaa"
    );
    let file = format!("# PR 9\n\n{first}\nfirst text\n## not a heading\nmore\n\n{third}\nthird text\n");
    fs::write(thread.root.join("T-0001/threads/ada-company-9.md"), file)?;
    let entries = vec![
        format!("{first}\nfirst text\n## not a heading\nmore"),
        second,
        format!("{third}\nthird text"),
    ];
    assert_eq!(thread.entries()?, entries);
    Ok(())
}

/// A thread with no file yet is each event's heading alone.
#[test]
fn a_thread_with_no_file_is_its_headings() -> Outcome {
    let thread = Thread::open()?;
    assert_eq!(thread.entries()?, thread.headings()?);
    Ok(())
}
