//! Opening a path the watcher follows or reads: never through a link at the path's last component (O_NOFOLLOW), never
//! blocking on a pipe (O_NONBLOCK), and only a regular file or a folder. A link or a pipe planted in a followed folder
//! then never makes the watcher read another file, such as a key, or hang.

#[cfg(target_os = "macos")]
use std::fs::{
    File,
    Metadata,
    OpenOptions,
};
#[cfg(target_os = "macos")]
use std::os::unix::fs::{
    MetadataExt,
    OpenOptionsExt,
};
use std::{
    io,
    path::Path,
};

/// A regular file or a folder, opened by its path.
#[derive(Debug)]
pub(crate) struct Plain(#[cfg(target_os = "macos")] File);

/// A file by device and inode: a writer that renames a new file into place makes another.
#[cfg(target_os = "macos")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct FileId {
    dev: u64,
    ino: u64,
}

#[cfg(target_os = "macos")]
impl From<&Metadata> for FileId {
    fn from(meta: &Metadata) -> FileId {
        FileId {
            dev: meta.dev(),
            ino: meta.ino(),
        }
    }
}

/// Why a path did not open as a plain file or folder.
#[derive(Debug)]
pub(crate) enum Refused {
    /// The open failed: the path does not exist, is not readable, or no descriptor was left.
    Open(io::Error),
    /// The path is a link, a socket, a pipe or a device.
    Kind,
}

impl Plain {
    /// Opens `path` for reading, adding `flags` to the open. An open that fails on a
    /// link, a socket or a pipe is refused
    /// for what the path is, not for how the open failed.
    #[cfg(target_os = "macos")]
    pub(crate) fn open(path: &Path, flags: i32) -> Result<Plain, Refused> {
        let file = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK | flags)
            .open(path)
            .map_err(|error| match Plain::check(path) {
                Err(Refused::Kind) => Refused::Kind,
                _ => Refused::Open(error),
            })?;
        let kind = file.metadata().map_err(Refused::Open)?.file_type();
        if kind.is_file() || kind.is_dir() {
            Ok(Plain(file))
        } else {
            Err(Refused::Kind)
        }
    }

    /// Whether the path is a plain file or folder, by its own entry, not a link's target.
    pub(crate) fn check(path: &Path) -> Result<(), Refused> {
        let kind = path.symlink_metadata().map_err(Refused::Open)?.file_type();
        if kind.is_file() || kind.is_dir() {
            Ok(())
        } else {
            Err(Refused::Kind)
        }
    }

    /// The open file.
    #[cfg(target_os = "macos")]
    pub(crate) fn file(self) -> File {
        self.0
    }
}
