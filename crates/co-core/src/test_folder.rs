//! The folders that tests make for their own files, known by a mark wherever they stand.

use std::{
    fs,
    io,
    path::Path,
    process,
};

use tempfile::TempDir;

use crate::IfThere as _;

/// The folder of a test's own files, short enough for the path of a socket below it, which has room for 103 bytes.
pub struct TestFolder;

impl TestFolder {
    /// The file in such a folder that names the process which made it, in a line.
    pub const MARK: &str = ".co-test";
    /// Where they stand.
    pub const BESIDE: &str = "/tmp";

    /// A new one, which goes as it is dropped. One whose process is killed before that is known by its mark.
    pub fn open() -> io::Result<TempDir> {
        let folder = tempfile::Builder::new()
            .prefix("co")
            .tempdir_in(TestFolder::BESIDE)?;
        fs::write(
            folder.path().join(TestFolder::MARK),
            format!("{}\n", process::id()),
        )?;
        Ok(folder)
    }

    /// The process that made `folder` for a test; none for any other folder, and for one whose mark is not whole.
    pub fn maker(folder: &Path) -> io::Result<Option<u32>> {
        let mark = folder.join(TestFolder::MARK);
        let is_file = fs::symlink_metadata(&mark).if_there()?;
        if !is_file.is_some_and(|held| held.is_file()) {
            return Ok(None);
        }
        let text = fs::read_to_string(&mark).if_there()?;
        Ok(text.and_then(|text| text.strip_suffix('\n')?.parse().ok()))
    }
}
