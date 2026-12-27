use std::{
    fs,
    io::ErrorKind,
};

use co_core::IfThere as _;

/// Break: take every error for a file that is not there.
#[test]
fn a_missing_file_is_none_and_any_other_error_stays_one() {
    let root = tempfile::tempdir().expect("a folder");
    let file = root.path().join("file");
    assert_eq!(
        fs::read(&file).if_there().expect("it is only missing"),
        None
    );
    fs::write(&file, "text").expect("it is written");
    assert_eq!(
        fs::read(&file).if_there().expect("it is read"),
        Some(b"text".to_vec())
    );
    let through = fs::read(file.join("below")).if_there();
    assert_eq!(
        through.expect_err("a file holds no other").kind(),
        ErrorKind::NotADirectory
    );
}
