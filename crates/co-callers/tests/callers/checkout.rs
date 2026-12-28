//! The files of a commit in a folder of their own.

use std::{
    fs,
    os::unix::fs::symlink,
};

use co_callers::Files;
use co_core::System;
use co_fixtures::github::Repo as _;

/// Breaks: lay a link as a link, and a reader of the folder is shown what stands outside; or lay what the clone holds now.
#[test]
fn a_reader_s_folder_holds_the_commit_and_no_way_out_of_it() {
    let outside = tempfile::tempdir().expect("a folder");
    fs::write(outside.path().join("own.txt"), "own").expect("written");
    let clone = tempfile::tempdir().expect("a folder");
    clone.path().run(&["init", "--quiet"]);
    fs::create_dir(clone.path().join("src")).expect("made");
    fs::write(clone.path().join("src/grate.rs"), "turns").expect("written");
    symlink(outside.path(), clone.path().join("away")).expect("a link");
    let commit = clone
        .path()
        .commit_all("the grate")
        .parse()
        .expect("a commit");
    fs::write(clone.path().join("src/grate.rs"), "stuck").expect("written");

    let folder = tempfile::tempdir().expect("a folder");
    let files = Files {
        clone: &clone.path().join(".git"),
        commit: &commit,
        runner: &System::default(),
    };
    files.lay_to_read(folder.path()).expect("laid");
    let read = |path: &str| fs::read_to_string(folder.path().join(path)).ok();
    assert_eq!(read("src/grate.rs").as_deref(), Some("turns"));
    assert_eq!(read("away").as_deref(), outside.path().to_str());
    assert_eq!(read("away/own.txt"), None);
}
