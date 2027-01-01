//! `PlainFolder::lay` writes a start's files, refusing a link in a file's place so a link cannot redirect a write to
//! the file it names — it is refused outright, never followed.

use std::{
    fs,
    os::unix::fs::symlink,
    path::{
        Path,
        PathBuf,
    },
};

use co_adapters::Written;
use co_staff::harness::Lay as _;
use co_sys::PlainFolder;
use tempfile::TempDir;

fn zshenv(text: &str) -> Written {
    Written {
        path: PathBuf::from(".zshenv"),
        text: text.to_owned(),
    }
}

/// A link in a laid file's place is refused, not followed: the file it names keeps its contents, and nothing of the
/// clearing line reaches it.
#[test]
fn a_link_in_a_laid_files_place_is_refused() {
    let root = TempDir::new().expect("a temp folder");
    let home =
        PlainFolder::made_below(root.path(), Path::new("state")).expect("the home");
    let target = root.path().join("outside");
    fs::write(&target, "kept").expect("the target");
    let link = root.path().join("state/.zshenv");
    symlink(&target, &link).expect("a link in the file's place");

    let refused = home.lay(&[zshenv("cleared\n")]);

    assert!(refused.is_err(), "a link in the file's place is refused");
    assert_eq!(
        fs::read_to_string(&target).expect("the target"),
        "kept",
        "the link was not followed"
    );
    assert!(
        fs::symlink_metadata(&link)
            .expect("the link")
            .file_type()
            .is_symlink(),
        "the link still stands, unwritten-through"
    );
}

/// With no link in its place, the file is written whole.
#[test]
fn a_laid_file_is_written_whole() {
    let root = TempDir::new().expect("a temp folder");
    let home =
        PlainFolder::made_below(root.path(), Path::new("state")).expect("the home");

    home.lay(&[zshenv("cleared\n")]).expect("the file is laid");

    assert_eq!(
        fs::read_to_string(root.path().join("state/.zshenv")).expect("the file"),
        "cleared\n"
    );
}

/// A path that is not a plain file name is refused, so a start cannot lay a file outside the home.
#[test]
fn a_path_that_is_not_a_plain_name_is_refused() {
    let root = TempDir::new().expect("a temp folder");
    let home =
        PlainFolder::made_below(root.path(), Path::new("state")).expect("the home");

    let refused = home.lay(&[Written {
        path: PathBuf::from("a/b"),
        text: "x".to_owned(),
    }]);

    assert!(refused.is_err(), "a nested path is refused");
}
