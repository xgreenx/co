//! A file opened or written by its path, never through a link.

#[cfg(target_vendor = "apple")]
use std::ffi::OsString;
#[cfg(not(target_vendor = "apple"))]
use std::fs;
#[cfg(target_vendor = "apple")]
use std::os::unix::ffi::OsStringExt as _;
#[cfg(not(target_vendor = "apple"))]
use std::os::unix::io::AsRawFd as _;
use std::{
    fs::{
        File,
        OpenOptions,
    },
    io::{
        self,
        Write as _,
    },
    os::unix::fs::OpenOptionsExt as _,
    path::{
        Path,
        PathBuf,
    },
};

#[cfg(target_vendor = "apple")]
use rustix::fs::getpath;

use crate::OwnFolder as _;

/// No link is followed at the path's last part, and no pipe is waited on.
const PLAIN: i32 = libc::O_NOFOLLOW | libc::O_NONBLOCK;

/// A file as it is opened, whatever its path leads to by now.
pub trait OpenedFile {
    /// Where it lies, without a link on the way.
    fn real_path(&self) -> io::Result<PathBuf>;
}

impl OpenedFile for File {
    #[cfg(target_vendor = "apple")]
    fn real_path(&self) -> io::Result<PathBuf> {
        let path = getpath(self)?;
        Ok(PathBuf::from(OsString::from_vec(path.into_bytes())))
    }

    #[cfg(not(target_vendor = "apple"))]
    fn real_path(&self) -> io::Result<PathBuf> {
        fs::read_link(format!("/proc/self/fd/{}", self.as_raw_fd()))
    }
}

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
        let file = OpenOptions::new()
            .read(true)
            .custom_flags(PLAIN)
            .open(self)?;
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
