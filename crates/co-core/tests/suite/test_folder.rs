//! The folders of tests, known by their mark.

use std::{
    error::Error,
    fs,
    os::unix::fs::symlink,
    process,
};

use co_core::TestFolder;

/// Breaks: leave the mark out; take a half written one for a number; or follow a link to another folder's mark.
#[test]
fn a_folder_of_a_test_names_its_maker_until_it_goes() -> Result<(), Box<dyn Error>> {
    let folder = TestFolder::open()?;
    let at = folder.path().to_owned();
    assert!(at.starts_with(TestFolder::BESIDE));
    assert_eq!(TestFolder::maker(&at)?, Some(process::id()));

    let other = tempfile::tempdir()?;
    assert_eq!(TestFolder::maker(other.path())?, None);
    let mark = other.path().join(TestFolder::MARK);
    for text in ["", "12", "a test\n"] {
        fs::write(&mark, text)?;
        assert_eq!(TestFolder::maker(other.path())?, None, "{text:?}");
    }
    fs::remove_file(&mark)?;
    symlink(at.join(TestFolder::MARK), &mark)?;
    assert_eq!(TestFolder::maker(other.path())?, None);

    drop(folder);
    assert!(!at.exists());
    Ok(())
}
