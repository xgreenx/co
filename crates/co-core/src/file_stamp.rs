//! When a file last changed, and whether it did since the last look at it, without reading it.

use std::{
    fs,
    fs::Metadata,
    io,
    os::unix::fs::MetadataExt,
    path::Path,
    time::SystemTime,
};

use jiff::Timestamp;
use serde::{
    Deserialize,
    Serialize,
};

use crate::IfThere as _;

/// A file's identity, length and last write: another one means that its text may differ.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileStamp {
    /// Its device and its number there.
    file: (u64, u64),
    /// Its length in bytes.
    pub length: u64,
    written: SystemTime,
}

impl FileStamp {
    /// How the file at `path` stands; none where there is none.
    pub fn of(path: &Path) -> io::Result<Option<FileStamp>> {
        let file = fs::metadata(path).if_there()?;
        file.as_ref().map(FileStamp::told_by).transpose()
    }

    /// How the file that `file` tells of stands.
    pub fn told_by(file: &Metadata) -> io::Result<FileStamp> {
        Ok(FileStamp {
            file: (file.dev(), file.ino()),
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
