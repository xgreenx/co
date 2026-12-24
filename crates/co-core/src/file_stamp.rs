//! Whether a file changed since the last look at it, without reading it.

use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::time::SystemTime;
use std::{fs, io};

use crate::IfThere as _;

/// A file's identity, length and last write: another one means that its text may differ.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileStamp {
    device: u64,
    inode: u64,
    /// Its length in bytes.
    pub length: u64,
    written: SystemTime,
}

impl FileStamp {
    /// How the file at `path` stands; none where there is none.
    pub fn of(path: &Path) -> io::Result<Option<FileStamp>> {
        let Some(file) = fs::metadata(path).if_there()? else {
            return Ok(None);
        };
        Ok(Some(FileStamp {
            device: file.dev(),
            inode: file.ino(),
            length: file.len(),
            written: file.modified()?,
        }))
    }
}
