//! The store's journal of task writes, which tells a reader that keeps the tasks which logs to read again.

use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;

use co_fixtures::store::GitStore;
use co_store::store::{JOURNAL, JOURNAL_LIMIT, JournalPlace, Journaled, Store, StoreError};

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

/// Names the tasks each write landed a log line of, none of the other logs, and nothing once read; the journal stays
/// out of the work tree and its commits. Break: `Write::tasks` that names no task, and the reader hears of nothing.
#[test]
fn a_write_names_the_tasks_whose_logs_it_landed_and_no_other_log() {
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
