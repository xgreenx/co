//! A copy of the store beside the company's own: each write that would land in the company's store, through a link to
//! one of its folders or files, is refused before it touches the disk, and the copy's own writes land.
use std::{
    fs,
    os::unix::fs::symlink,
    path::{
        Path,
        PathBuf,
    },
};

use co_fixtures::{
    Suite,
    tasks::{
        TaskFolder,
        session,
    },
};
use co_store::{
    roster::FOLDER,
    store::{
        LiveStore,
        Store,
        StoreError,
    },
    task::TaskFile,
};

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
        live.store()
            .append_line("the live store's own")
            .expect("the live staff log");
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
        self.store_at(self.folder())
    }

    /// The store in `folder`, beside the company's.
    fn store_at(&self, folder: PathBuf) -> Store {
        Store::folder(folder)
            .beside(LiveStore::at(self.live.root()).expect("the live store"))
    }

    /// Each file of the company's staff log, with its text.
    fn live_staff(&self) -> Vec<(PathBuf, String)> {
        files(&self.live.root().join(FOLDER))
    }
}

/// A store whose staff log is written.
trait Appends {
    /// Appends [`LINE`] to its staff log.
    fn append_line(&self, why: &str) -> Result<(), StoreError>;
}

impl Appends for Store {
    fn append_line(&self, why: &str) -> Result<(), StoreError> {
        self.log(FOLDER, why, |_| Ok::<_, StoreError>(vec![LINE.to_owned()]))
    }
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
    symlink(
        beside.live.root().join(FOLDER),
        beside.folder().join(FOLDER),
    )
    .expect("a link to the live staff folder");
    let before = beside.live_staff();

    let refused = beside
        .store()
        .append_line("through a linked folder")
        .expect_err("no write into the live store");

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
        symlink(live, staff.join(live.file_name().expect("a file name")))
            .expect("a link to a live staff file");
    }

    let refused = beside
        .store()
        .append_line("through a linked file")
        .expect_err("no write into the live store");

    assert!(matches!(refused, StoreError::IntoLive { .. }), "{refused}");
    assert_eq!(beside.live_staff(), before);
}

/// A file a write replaces whole is written beside its place and renamed onto it; neither lands in the company's store
/// through a copy whose own folder is a link to it.
///
/// Break: drop the copy's check of each write's folder, and the renamed file stands in the live task's folder.
#[test]
fn a_rename_onto_a_file_of_the_company_store_is_refused() {
    let beside = Beside::new();
    let linked = beside.copy.root().join("linked");
    symlink(beside.live.root(), &linked).expect("a link to the live store");
    let plan = beside.live.root().join("T-0001").join("plan.md");
    let before = fs::read(&plan).ok();

    let refused = beside
        .store_at(linked)
        .write(|write| {
            write.replace(
                "T-0001",
                TaskFile::Plan,
                |_| Ok::<_, StoreError>("forged\n".to_owned()),
                "plan.md",
            )
        })
        .expect_err("no rename into the live store");

    assert!(matches!(refused, StoreError::IntoLive { .. }), "{refused}");
    assert_eq!(fs::read(&plan).ok(), before);
}

/// A copy with no link writes into itself, and the company's store keeps what it held.
#[test]
fn a_copy_writes_into_itself() {
    let beside = Beside::new();
    let before = beside.live_staff();

    beside
        .store()
        .append_line("into the copy")
        .expect("the copy's own staff log");

    assert_eq!(beside.live_staff(), before);
    let written = files(&beside.folder().join(FOLDER));
    assert_eq!(written.len(), 1);
    assert!(written[0].1.contains(r#""kind": "forged""#), "{written:?}");
}
