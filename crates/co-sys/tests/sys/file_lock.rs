//! A lock is free once its holders let it go.

use co_sys::FileLock;

/// Each child has a copy of the file for a moment as it starts; here a copy stays. Break: drop the lock without an
/// unlock, and the second take finds it held.
#[test]
fn a_lock_let_go_is_free_whoever_has_a_copy_of_its_file() {
    let folder = tempfile::tempdir().expect("a folder");
    let path = folder.path().join("lock");
    let held = FileLock::open(&path).expect("nobody holds it");
    let copy = held.file().try_clone().expect("a copy");
    assert!(
        FileLock::try_open(&path).expect("it opens").is_none(),
        "held"
    );
    drop(held);
    assert!(
        FileLock::try_open(&path).expect("it opens").is_some(),
        "let go"
    );
    drop(copy);
}

/// Breaks: let a share keep another out; give the whole beside a share; or a share beside the whole.
#[test]
fn shares_of_a_lock_go_together_and_never_beside_the_whole() {
    let folder = tempfile::tempdir().expect("a folder");
    let path = folder.path().join("lock");
    let share = || FileLock::try_share(&path).expect("it opens");
    let whole = || FileLock::try_open(&path).expect("it opens");
    let (one, other) = (share(), share());
    assert!(one.is_some() && other.is_some());
    assert!(whole().is_none());
    drop((one, other));
    let held = whole();
    assert!(held.is_some() && share().is_none());
}
