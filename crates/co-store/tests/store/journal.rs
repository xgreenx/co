//! The store's journal of writes, which tells a reader that keeps the tasks which of them to read again.

use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;

use co_fixtures::store::GitStore;
use co_store::store::{JOURNAL, JOURNAL_LIMIT, JournalPlace, Journaled, Store, StoreError};
use co_store::task::TaskFile;

/// A store's git work tree and the store over it.
struct Journal {
    fixture: GitStore,
    store: Store,
}

impl Journal {
    fn open() -> Journal {
        let fixture = GitStore::open();
        let store = fixture.store();
        Journal { fixture, store }
    }

    /// One write appending a line to the log of each of `folders`.
    fn write(&self, folders: &[&str]) {
        self.store
            .write(|write| {
                for folder in folders {
                    write.add_lines(folder, &["a line".to_owned()], "test")?;
                }
                Ok::<_, StoreError>(())
            })
            .unwrap_or_else(|e| panic!("{e}"));
    }

    /// What the journal names since `place`, and the place after.
    fn read(&self, place: Option<JournalPlace>) -> (Journaled, JournalPlace) {
        self.store.journaled(place).unwrap_or_else(|e| panic!("{e}"))
    }

    /// The journal's file, in the store's git folder.
    fn file(&self) -> PathBuf {
        PathBuf::from(self.fixture.git(&["rev-parse", "--absolute-git-dir"]).trim()).join(JOURNAL)
    }
}

/// Tells the reader of each task a write landed a log line of, of no other folder, and of nothing once read; the journal
/// stays out of the work tree and its commits. Break: `Write::folders` that names none, and the reader hears of nothing.
#[test]
fn a_reader_hears_of_the_tasks_whose_logs_were_written_and_of_no_other_folder() {
    let journal = Journal::open();
    let (before, missing) = journal.read(None);
    assert_eq!((before, missing), (Journaled::Any, JournalPlace::Missing));
    assert_eq!(journal.read(Some(missing)).0, Journaled::Nothing);
    journal.write(&["T-0001"]);
    let (first, place) = journal.read(Some(missing));
    assert_eq!(first, Journaled::Any);

    journal.write(&["T-0002", "T-0003"]);
    journal.write(&["staff", "decisions"]);
    journal.write(&["T-0002"]);

    let (since, place) = journal.read(Some(place));
    let tasks = BTreeSet::from(["T-0002".to_owned(), "T-0003".to_owned()]);
    assert_eq!(since, Journaled::Tasks(tasks));
    assert_eq!(journal.read(Some(place)).0, Journaled::Nothing);
    assert_eq!(journal.fixture.status(), "");
    assert!(!journal.fixture.tree().contains(&JOURNAL.to_owned()));
}

/// A journal past its limit starts anew at the next write, and a reader still inside the old one reads every log once,
/// then follows the new one. Break: a reader that keeps its offset across files, and reads the new journal from the
/// old one's offset, past its line.
#[test]
fn a_journal_past_its_limit_starts_anew_and_its_readers_read_every_log_once() {
    let journal = Journal::open();
    journal.write(&["T-0001"]);
    let (_, place) = journal.read(None);
    let full = usize::try_from(JOURNAL_LIMIT).unwrap_or_else(|e| panic!("{e}"));
    fs::write(journal.file(), vec![b'\n'; full]).unwrap_or_else(|e| panic!("{e}"));

    journal.write(&["T-0002"]);
    let (anew, place) = journal.read(Some(place));
    assert_eq!(anew, Journaled::Any);
    assert_eq!(
        fs::read_to_string(journal.file()).unwrap_or_else(|e| panic!("{e}")),
        "T-0002\n"
    );

    journal.write(&["T-0003"]);
    let tasks = BTreeSet::from(["T-0003".to_owned()]);
    assert_eq!(journal.read(Some(place)).0, Journaled::Tasks(tasks));
}

/// A task's plan written whole names its task, a log outside the tasks names its folder, and both grow the file, which
/// a reader that waits for any change follows. Break: `Write::folders` that leaves out the replaced files, and the
/// plan's write says nothing.
#[test]
fn a_rewritten_plan_names_its_task_and_another_folder_its_own_name() {
    let journal = Journal::open();
    journal.write(&["T-0001"]);
    let (_, place) = journal.read(None);

    journal
        .store
        .write(|write| {
            write.replace(
                "T-0001",
                TaskFile::Plan,
                |_| Ok::<_, StoreError>("a plan\n".to_owned()),
                "plan.md",
            )?;
            Ok::<_, StoreError>(())
        })
        .unwrap_or_else(|e| panic!("{e}"));
    let (planned, place) = journal.read(Some(place));
    assert_eq!(planned, Journaled::Tasks(BTreeSet::from(["T-0001".to_owned()])));

    journal.write(&["decisions"]);
    assert_eq!(journal.read(Some(place)).0, Journaled::Nothing);
    assert_eq!(
        fs::read_to_string(journal.file()).unwrap_or_else(|e| panic!("{e}")),
        "T-0001\nT-0001\ndecisions\n"
    );
}

/// A plan a person edited in place names its task once a write commits the edit, even a write that adds nothing itself.
/// Break: `Store::settle` that names no folder of the edits it commits.
#[test]
fn an_edit_made_by_hand_names_its_task_once_it_is_committed() {
    let journal = Journal::open();
    journal.write(&["T-0001"]);
    let (_, place) = journal.read(None);

    fs::write(journal.fixture.root().join("T-0001/plan.md"), "an edit\n").unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(journal.read(Some(place)).0, Journaled::Nothing);
    journal.write(&[]);
    assert_eq!(
        journal.read(Some(place)).0,
        Journaled::Tasks(BTreeSet::from(["T-0001".to_owned()]))
    );
}
