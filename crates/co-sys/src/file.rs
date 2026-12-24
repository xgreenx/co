//! A file opened or written by its path, never through a link.

use std::fs::{File, OpenOptions};
use std::io::{self, Write as _};
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::Path;

use crate::OwnFolder as _;

/// No link is followed at the path's last part, and no pipe is waited on.
const PLAIN: i32 = libc::O_NOFOLLOW | libc::O_NONBLOCK;

/// A regular file by its path.
pub trait PlainFile {
    /// The file opened to read; none where the path is no regular file, as a pipe or a folder. A link is an error,
    /// `ELOOP`.
    fn open_plain(&self) -> io::Result<Option<File>>;

    /// Adds `line` and its end in one write, so that lines written at once each stay whole. A missing file is made for
    /// this user alone, and so is each missing folder above it; one that stands keeps its permissions.
    fn append_line(&self, line: Vec<u8>) -> io::Result<()>;
}

impl PlainFile for Path {
    fn open_plain(&self) -> io::Result<Option<File>> {
        let file = OpenOptions::new().read(true).custom_flags(PLAIN).open(self)?;
        Ok(file.metadata()?.is_file().then_some(file))
    }

    fn append_line(&self, mut line: Vec<u8>) -> io::Result<()> {
        if let Some(folder) = self.parent() {
            folder.make_own()?;
        }
        line.push(b'\n');
        OpenOptions::new()
            .append(true)
            .create(true)
            .mode(0o600)
            .custom_flags(PLAIN)
            .open(self)?
            .write_all(&line)
    }
}
