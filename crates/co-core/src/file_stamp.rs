//! Whether a file changed since the last look at it, without reading it.

use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::time::SystemTime;
use std::{fs, io};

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
        match fs::metadata(path) {
            Ok(file) => Ok(Some(FileStamp {
                device: file.dev(),
                inode: file.ino(),
                length: file.len(),
                written: file.modified()?,
            })),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }
}
