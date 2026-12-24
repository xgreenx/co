//! A file opened by its path, never through a link.

use std::fs::{File, OpenOptions};
use std::io;
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::Path;

/// No link is followed at the path's last part, and no pipe is waited on.
const PLAIN: i32 = libc::O_NOFOLLOW | libc::O_NONBLOCK;

/// A regular file by its path.
pub trait PlainFile {
    /// The file opened to read; none where the path is no regular file, as a pipe or a folder. A link is an error,
    /// `ELOOP`.
    fn open_plain(&self) -> io::Result<Option<File>>;
}

impl PlainFile for Path {
    fn open_plain(&self) -> io::Result<Option<File>> {
        let file = OpenOptions::new().read(true).custom_flags(PLAIN).open(self)?;
        Ok(file.metadata()?.is_file().then_some(file))
    }
}
