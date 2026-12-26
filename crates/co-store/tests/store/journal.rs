//! The store's journal of writes, which tells a reader that keeps the tasks when to read again.

use std::{
    fs,
    path::PathBuf,
};

use co_core::FileStamp;
use co_fixtures::store::GitStore;
use co_store::{
    store::{
        JOURNAL,
        JOURNAL_LIMIT,
        Store,
        StoreError,
    },
    task::TaskFile,
};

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

    /// How the journal stands.
    fn written(&self) -> Option<FileStamp> {
        self.store.written().unwrap_or_else(|e| panic!("{e}"))
    }

    /// The folders the journal names, one per line.
    fn lines(&self) -> String {
        fs::read_to_string(self.file()).unwrap_or_else(|e| panic!("{e}"))
    }

    /// The journal's file, in the store's git folder.
    fn file(&self) -> PathBuf {
        PathBuf::from(
            self.fixture
                .git(&["rev-parse", "--absolute-git-dir"])
                .trim(),
        )
        .join(JOURNAL)
    }
}

/// Each write changes the journal, whichever folder it wrote, and a look changes nothing; the journal stays out of the
/// work tree and its commits. Break: `Write::folders` that names none, and no write changes it.
#[test]
fn every_write_changes_the_journal() {
    let journal = Journal::open();
    assert_eq!(journal.written(), None);
    let mut before = None;
    for folders in [
        &["T-0001"][..],
        &["T-0002", "T-0003"],
        &["staff", "decisions"],
    ] {
        journal.write(folders);
        let after = journal.written();
        assert_ne!(after, before, "{folders:?}");
        assert_eq!(journal.written(), after, "a second look");
        before = after;
    }
    assert_eq!(journal.fixture.status(), "");
    assert!(!journal.fixture.tree().contains(&JOURNAL.to_owned()));
}

/// A journal past its limit starts anew at the next write. Break: append to it whatever its size.
#[test]
fn a_journal_past_its_limit_starts_anew() {
    let journal = Journal::open();
    journal.write(&["T-0001"]);
    let full = usize::try_from(JOURNAL_LIMIT).unwrap_or_else(|e| panic!("{e}"));
    fs::write(journal.file(), vec![b'\n'; full]).unwrap_or_else(|e| panic!("{e}"));
    let before = journal.written();

    journal.write(&["T-0002"]);
    assert_ne!(journal.written(), before);
    assert_eq!(journal.lines(), "T-0002\n");
}

/// Break: `Write::folders` that leaves out the replaced files, and the plan's write says nothing.
#[test]
fn a_plan_written_whole_is_journaled() {
    let journal = Journal::open();
    journal.write(&["T-0001"]);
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
    assert_eq!(journal.lines(), "T-0001\nT-0001\n");
}

/// A plan a person edited in place is journaled once a write commits the edit, even a write that adds nothing itself.
/// Break: `Store::settle` that names no folder of the edits it commits.
#[test]
fn an_edit_made_by_hand_is_journaled_once_it_is_committed() {
    let journal = Journal::open();
    journal.write(&["T-0001"]);
    let before = journal.written();

    fs::write(journal.fixture.root().join("T-0001/plan.md"), "an edit\n")
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(journal.written(), before);
    journal.write(&[]);
    assert_ne!(journal.written(), before);
    assert_eq!(journal.lines(), "T-0001\nT-0001\n");
}
