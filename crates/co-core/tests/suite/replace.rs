//! `Replace`: a file is replaced whole, for its owner alone.

use std::fs::{self, Permissions};
use std::os::unix::fs::{PermissionsExt as _, symlink};

use co_core::Replace as _;

/// The new file holds the new bytes for its owner alone, and nothing is left beside it. Break: write into the old
/// file, which keeps its mode.
#[test]
fn a_replaced_file_is_its_owners_alone() {
    let folder = tempfile::tempdir().expect("a folder");
    let path = folder.path().join("state.json");
    fs::write(&path, "the old, longer text").expect("the old file");
    fs::set_permissions(&path, Permissions::from_mode(0o644)).expect("its mode");
    path.replace_with(b"new").expect("replaced");
    assert_eq!(fs::read(&path).expect("the file"), b"new");
    let mode = fs::metadata(&path).expect("the file's mode").permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
    assert_eq!(fs::read_dir(folder.path()).expect("the folder").count(), 1);
}

/// A link at the path goes and its target stays as it was. Break: `fs::write`, which follows the link.
#[test]
fn a_link_is_replaced_and_never_written_through() {
    let folder = tempfile::tempdir().expect("a folder");
    let (target, link) = (folder.path().join("target"), folder.path().join("link"));
    fs::write(&target, "kept").expect("the target");
    symlink(&target, &link).expect("the link");
    link.replace_with(b"new").expect("replaced");
    assert!(!link.is_symlink());
    assert_eq!(fs::read(&target).expect("the target"), b"kept");
}

/// A write that fails leaves no new file behind. Break: a spare file that a failed rename leaves.
#[test]
fn a_failed_replace_leaves_nothing_beside_the_path() {
    let folder = tempfile::tempdir().expect("a folder");
    let path = folder.path().join("a-folder");
    fs::create_dir(&path).expect("a folder in the file's place");
    path.replace_with(b"new").expect_err("no file replaces a folder");
    assert_eq!(fs::read_dir(folder.path()).expect("the folder").count(), 1);
}

/// Break: leave the spare file, or write into the old one.
#[test]
fn a_synced_replace_leaves_the_new_file_alone() {
    let folder = tempfile::tempdir().expect("a folder");
    let path = folder.path().join("state.json");
    for text in ["the old, longer text", "new"] {
        path.replace_synced(text.as_bytes()).expect("replaced");
        assert_eq!(fs::read_to_string(&path).expect("the file"), text);
    }
    let mode = fs::metadata(&path).expect("the file's mode").permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
    assert_eq!(fs::read_dir(folder.path()).expect("the folder").count(), 1);
}

/// A program is laid runnable, and a mode that lets others write is refused before a file is made. Break: set the mode
/// after the write, or drop the refusal.
#[test]
fn a_file_replaced_with_a_mode_takes_it_and_never_one_others_write() {
    let folder = tempfile::tempdir().expect("a folder");
    let path = folder.path().join("hook");
    path.replace_as(b"#!/bin/sh\n", 0o755).expect("replaced");
    let mode = fs::metadata(&path).expect("the file's mode").permissions().mode();
    assert_eq!(mode & 0o777, 0o755);
    path.replace_as(b"other", 0o775)
        .expect_err("a mode the group writes is refused");
    assert_eq!(fs::read(&path).expect("the file"), b"#!/bin/sh\n");
    assert_eq!(fs::read_dir(folder.path()).expect("the folder").count(), 1);
}
