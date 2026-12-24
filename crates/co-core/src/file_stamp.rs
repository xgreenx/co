//! When a file last changed, and whether it did since the last look at it, without reading it.

use std::fs::Metadata;
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::time::SystemTime;
use std::{fs, io};

use jiff::Timestamp;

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
        fs::metadata(path)
            .if_there()?
            .as_ref()
            .map(FileStamp::try_from)
            .transpose()
    }
}

impl TryFrom<&Metadata> for FileStamp {
    type Error = io::Error;

    fn try_from(file: &Metadata) -> io::Result<FileStamp> {
        Ok(FileStamp {
            device: file.dev(),
            inode: file.ino(),
            length: file.len(),
            written: file.modified()?,
        })
    }
}

/// A file's last change as an instant.
pub trait LastChange {
    /// When it last changed; none where the system keeps no such time.
    fn changed(&self) -> Option<Timestamp>;
}

impl LastChange for Metadata {
    fn changed(&self) -> Option<Timestamp> {
        Timestamp::try_from(self.modified().ok()?).ok()
    }
}
