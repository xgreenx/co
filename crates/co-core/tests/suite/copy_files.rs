//! The files of a folder copied into another one.

use std::{
    error::Error,
    fs,
    os::unix::fs::symlink,
    path::Path,
};

use co_core::CopyFiles as _;
use tempfile::tempdir;

/// Breaks: follow a link; look for what is left out at the top alone; or leave out the folders below.
#[test]
fn a_copy_has_the_files_at_every_depth_but_no_link_and_nothing_left_out()
-> Result<(), Box<dyn Error>> {
    let folder = tempdir()?;
    let (from, to) = (folder.path().join("from"), folder.path().join("to/copy"));
    fs::create_dir_all(from.join("below/.git"))?;
    fs::write(folder.path().join("outside"), "outside")?;
    fs::write(from.join("top"), "top")?;
    fs::write(from.join("below/deep"), "deep")?;
    fs::write(from.join("below/.git/config"), "history")?;
    symlink(folder.path().join("outside"), from.join("link"))?;

    let mut files = from.plain_files(&[".git"])?;
    files.sort();
    assert_eq!(files, [Path::new("below/deep"), Path::new("top")]);
    from.copy_files(&to, &[".git"])?;

    assert_eq!(fs::read_to_string(to.join("top"))?, "top");
    assert_eq!(fs::read_to_string(to.join("below/deep"))?, "deep");
    assert!(!to.join("below/.git").exists());
    assert!(fs::symlink_metadata(to.join("link")).is_err());

    let error = from.join("nowhere").copy_files(&to, &[]).unwrap_err();
    assert_eq!(error.path, from.join("nowhere"));
    Ok(())
}
