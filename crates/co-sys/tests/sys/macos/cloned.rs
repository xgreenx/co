//! A clone by path.

use std::{
    error::Error,
    fs,
};

use co_sys::ClonedByPath as _;

/// Breaks: say that a clone is there where macOS refused it; or leave out what a folder holds.
#[test]
fn a_folder_is_cloned_with_what_it_holds() -> Result<(), Box<dyn Error>> {
    let folder = tempfile::tempdir()?;
    let (from, to) = (folder.path().join("from"), folder.path().join("to"));
    fs::create_dir(&from)?;
    fs::write(from.join("word"), "made up")?;
    from.cloned_to(&to)?;
    assert_eq!(fs::read_to_string(to.join("word"))?, "made up");
    assert!(from.cloned_to(&to).is_err(), "something stands there");
    Ok(())
}
