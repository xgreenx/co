//! `Prepared`: a folder made once and copied into each test.

use std::{
    error::Error,
    fs,
    os::unix::fs::PermissionsExt,
    sync::atomic::{
        AtomicU32,
        Ordering,
    },
    thread,
    time::Duration,
};

use co_fixtures::{
    Prepared,
    Suite,
    store::GitStore,
};

/// Every test of the program shares one filling, and each copy is its own. Breaks: fill at each copy (eight fillings),
/// or hand out the kept folder itself (the second test reads the first one's write).
#[test]
fn a_folder_is_filled_once_and_each_copy_is_its_own() -> Result<(), Box<dyn Error>> {
    static FILLED: AtomicU32 = AtomicU32::new(0);
    static FOLDER: Prepared = Prepared::new("filled-once", |folder| {
        FILLED.fetch_add(1, Ordering::SeqCst);
        fs::create_dir(folder.join("bin"))?;
        fs::write(folder.join("bin/run"), "first")?;
        fs::set_permissions(folder.join("bin/run"), fs::Permissions::from_mode(0o755))?;
        Ok(())
    });
    let suite = Suite::open()?;
    let mine = suite.root().join("mine");
    FOLDER.copy(&mine)?;
    fs::write(mine.join("bin/run"), "changed")?;
    for n in 0..7 {
        let copy = suite.root().join(n.to_string());
        FOLDER.copy(&copy)?;
        assert_eq!(fs::read_to_string(copy.join("bin/run"))?, "first");
        assert_eq!(
            fs::metadata(copy.join("bin/run"))?.permissions().mode() & 0o777,
            0o755
        );
    }
    // None when an earlier run of this build left it.
    assert!(FILLED.load(Ordering::SeqCst) <= 1);
    Ok(())
}

/// A folder is whole from the moment another thread or program can find it. Break: fill it under its own name; a copy
/// made meanwhile lacks the file.
#[test]
fn a_folder_being_filled_is_never_copied_half() -> Result<(), Box<dyn Error>> {
    static FOLDER: Prepared = Prepared::new("slow", |folder| {
        #[expect(clippy::disallowed_methods, reason = "the folder fills slowly")]
        thread::sleep(Duration::from_millis(200));
        fs::write(folder.join("last"), "whole")?;
        Ok(())
    });
    let suite = Suite::open()?;
    thread::scope(|scope| {
        for n in 0..8 {
            let copy = suite.root().join(n.to_string());
            scope.spawn(move || {
                FOLDER.copy(&copy).expect("a copy");
                assert_eq!(
                    fs::read_to_string(copy.join("last")).expect("its file"),
                    "whole"
                );
            });
        }
    });
    Ok(())
}

/// Two stores share no commit made after they opened, and each is clean at its base.
#[test]
fn a_store_opens_clean_at_its_first_commit() {
    let (one, two) = (GitStore::open(), GitStore::open());
    one.git(&["commit", "-q", "--allow-empty", "-m", "mine"]);
    assert_eq!(
        (one.base.as_str(), two.status()),
        (two.head().as_str(), String::new())
    );
    assert_eq!(one.subjects(), ["mine"]);
    assert!(two.subjects().is_empty());
}
