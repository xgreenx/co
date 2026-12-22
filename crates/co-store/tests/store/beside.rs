//! A copy of the store beside the company's own: each write that would land in the company's store, through a link to
//! one of its folders or files, is refused before it touches the disk, and the copy's own writes land.
use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};

use co_fixtures::Suite;
use co_fixtures::tasks::{TaskFolder, session};
use co_store::roster::FOLDER;
use co_store::store::{LiveStore, Store, StoreError};

/// The line each write appends to the staff log.
const LINE: &str = r#"{"v": 1, "kind": "forged"}"#;

/// The company's store, holding one task and a staff log, and an empty copy's folder beside it.
struct Beside {
    live: TaskFolder,
    copy: Suite,
}

impl Beside {
    fn new() -> Beside {
        let live = TaskFolder::open();
        live.create("One", &session("local_x"));
        fs::create_dir_all(live.root().join("T-0001").join("notes")).expect("a folder of the task");
        append(live.store(), "the live store's own").expect("the live staff log");
        let copy = Suite::open().expect("a folder");
        fs::create_dir_all(copy.root().join("copy")).expect("the copy's folder");
        Beside { live, copy }
    }

    /// The copy's folder.
    fn folder(&self) -> PathBuf {
        self.copy.root().join("copy")
    }

    /// The copy's store, beside the company's.
    fn store(&self) -> Store {
        Store::folder(self.folder()).beside(LiveStore::at(self.live.root()).expect("the live store"))
    }

    /// Each file of the company's staff log, with its text.
    fn live_staff(&self) -> Vec<(PathBuf, String)> {
        files(&self.live.root().join(FOLDER))
    }
}

/// `store`'s staff log with [`LINE`] appended.
fn append(store: &Store, why: &str) -> Result<(), StoreError> {
    store.log(FOLDER, why, |_| Ok::<_, StoreError>(vec![LINE.to_owned()]))
}

/// Each file under `folder`, with its text, by path.
fn files(folder: &Path) -> Vec<(PathBuf, String)> {
    let mut found: Vec<(PathBuf, String)> = fs::read_dir(folder)
        .expect("the folder")
        .map(|entry| entry.expect("an entry").path())
        .filter(|path| path.is_file())
        .map(|path| {
            let text = fs::read_to_string(&path).expect("the file's text");
            (path, text)
        })
        .collect();
    found.sort();
    found
}

/// Break: drop the copy's check of each write's folder, and the line lands in the company's staff log through the
/// copy's link to its folder.
#[test]
fn a_write_through_a_link_to_a_folder_of_the_company_store_is_refused() {
    let beside = Beside::new();
    symlink(beside.live.root().join(FOLDER), beside.folder().join(FOLDER)).expect("a link to the live staff folder");
    let before = beside.live_staff();

    let refused = append(&beside.store(), "through a linked folder").expect_err("no write into the live store");

    assert!(matches!(refused, StoreError::IntoLive { .. }), "{refused}");
    assert_eq!(beside.live_staff(), before);
}

/// A link to one file of the company's store, in a folder of the copy's own, is refused as the write's own file.
#[test]
fn a_write_through_a_link_to_a_file_of_the_company_store_is_refused() {
    let beside = Beside::new();
    let before = beside.live_staff();
    let staff = beside.folder().join(FOLDER);
    fs::create_dir_all(&staff).expect("the copy's staff folder");
    for (live, _) in &before {
        symlink(live, staff.join(live.file_name().expect("a file name"))).expect("a link to a live staff file");
    }

    let refused = append(&beside.store(), "through a linked file").expect_err("no write into the live store");

    assert!(matches!(refused, StoreError::IntoLive { .. }), "{refused}");
    assert_eq!(beside.live_staff(), before);
}

/// A file a write replaces whole is written beside its place and renamed onto it; neither lands in the company's store
/// through the copy's link to a task's folder, one folder above the file.
///
/// Break: drop the copy's check of each write's folder, and the renamed file stands in the live task's folder.
#[test]
fn a_rename_onto_a_file_of_the_company_store_is_refused() {
    let beside = Beside::new();
    symlink(beside.live.root().join("T-0001"), beside.folder().join("T-0001")).expect("a link to the live task");
    let notes = beside.live.root().join("T-0001").join("notes");

    let refused = beside
        .store()
        .write(|write| {
            write.replace(
                "T-0001",
                "notes/forged.md",
                |_| Ok::<_, StoreError>("forged\n".to_owned()),
                "notes",
            )
        })
        .expect_err("no rename into the live store");

    assert!(matches!(refused, StoreError::IntoLive { .. }), "{refused}");
    assert_eq!(fs::read_dir(&notes).expect("the live task's notes").count(), 0);
}

/// A copy with no link writes into itself, and the company's store keeps what it held.
#[test]
fn a_copy_writes_into_itself() {
    let beside = Beside::new();
    let before = beside.live_staff();

    append(&beside.store(), "into the copy").expect("the copy's own staff log");

    assert_eq!(beside.live_staff(), before);
    let written = files(&beside.folder().join(FOLDER));
    assert_eq!(written.len(), 1);
    assert!(written[0].1.contains(r#""kind": "forged""#), "{written:?}");
}
