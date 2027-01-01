//! A lock is free once its holder lets it go.

use std::{
    os::unix::fs::symlink,
    time::Duration,
};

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

/// Breaks: wait past the time that was given; take a lock that is held; or keep it once nobody waits for it any more.
#[test]
fn a_lock_is_waited_for_no_longer_than_asked() {
    let folder = tempfile::tempdir().expect("a folder");
    let path = folder.path().join("lock");
    let held = FileLock::open(&path).expect("nobody holds it");
    let within = |most| FileLock::open_within(&path, most).expect("it opens");
    assert!(within(Duration::ZERO).is_none(), "held");
    drop(held);
    // The wait that was given up may hold it for a moment.
    assert!(within(Duration::from_secs(60)).is_some(), "let go");
}

/// Break: open without `O_NOFOLLOW`, and the lock makes the file that the link names.
#[test]
fn a_link_at_the_place_of_a_lock_is_refused() {
    let folder = tempfile::tempdir().expect("a folder");
    let (path, named) = (folder.path().join("lock"), folder.path().join("named"));
    symlink(&named, &path).expect("a link");
    FileLock::open(&path).expect_err("a link");
    FileLock::try_open(&path).expect_err("a link");
    FileLock::open_within(&path, Duration::ZERO).expect_err("a link");
    assert!(!named.exists());
}
