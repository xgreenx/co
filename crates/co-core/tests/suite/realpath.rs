//! `Realpath`: each link of a path is followed, to a target that does not exist too.

use std::{
    fs,
    os::unix::fs::symlink,
};

use co_core::Realpath;

/// A link is followed to a target that does not exist. Break: keep a link whose target is missing as written, and it
/// answers the link.
#[test]
fn a_dangling_link_gives_its_missing_target() {
    let dir = tempfile::tempdir().expect("a folder");
    let root = dir.path().realpath();
    symlink(root.join("missing/file"), root.join("link")).expect("the link is made");
    assert_eq!(root.join("link").realpath(), root.join("missing/file"));
}

/// A relative target resolves from the link's folder, and a `..` after a link from the link's target.
#[test]
fn a_relative_link_resolves_from_its_folder() {
    let dir = tempfile::tempdir().expect("a folder");
    let root = dir.path().realpath();
    fs::create_dir_all(root.join("links/deep")).expect("the link folder is made");
    symlink("../../home", root.join("links/deep/up")).expect("the relative link is made");
    symlink("links/deep", root.join("deep")).expect("the folder link is made");
    assert_eq!(root.join("deep/up/file").realpath(), root.join("home/file"));
    assert_eq!(
        root.join("deep/../home").realpath(),
        root.join("links/home")
    );
}

/// A link to itself is kept as written rather than followed forever.
#[test]
fn a_link_loop_stays_as_written() {
    let dir = tempfile::tempdir().expect("a folder");
    let root = dir.path().realpath();
    symlink(root.join("loop"), root.join("loop")).expect("the loop is made");
    assert_eq!(root.join("loop/y").realpath(), root.join("loop/y"));
}
