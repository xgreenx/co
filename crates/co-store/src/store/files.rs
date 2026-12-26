//! The store's files on disk: read and appended without following a link or waiting on a pipe, replaced whole.

use std::{
    fs::{
        self,
        File,
        OpenOptions,
    },
    io::{
        self,
        Read,
        Write,
    },
    os::unix::fs::OpenOptionsExt,
    path::Path,
};

use co_core::replace::beside;
use co_sys::{
    PlainFile as _,
    Used,
};
use sha1::{
    Digest,
    Sha1,
};

/// The mode of every file the store writes.
const MODE: u32 = 0o644;

/// A file of the store, at its path on disk.
pub(crate) struct OnDisk<'p>(pub(crate) &'p Path);

impl OnDisk<'_> {
    /// The file opened to read; none when it is missing, a link, behind a file, or no regular file, as a named pipe
    /// nobody writes to.
    pub(crate) fn open(&self) -> io::Result<Option<File>> {
        match self.0.open_plain() {
            Err(e)
                if e.kind() == io::ErrorKind::NotFound
                    || matches!(e.raw_os_error(), Some(libc::ELOOP | libc::ENOTDIR)) =>
            {
                Ok(None)
            }
            opened => opened,
        }
    }

    /// The file's content; none unless it is a regular file, since git lists no named pipe and a link's target is not
    /// ours.
    pub(crate) fn read(&self) -> io::Result<Option<Vec<u8>>> {
        let Some(mut file) = self.open()? else {
            return Ok(None);
        };
        let mut data = Vec::new();
        file.read_to_end(&mut data)?;
        Used::file(data.len());
        Ok(Some(data))
    }

    /// Appends `data` with one system call where the system takes it whole, so a reader without the lock sees all of it
    /// or nothing. A link is refused, and a named pipe nobody reads is refused rather than waited on.
    pub(crate) fn append(&self, data: &[u8]) -> io::Result<()> {
        if let Some(folder) = self.0.parent() {
            fs::create_dir_all(folder)?;
        }
        OpenOptions::new()
            .append(true)
            .create(true)
            .mode(MODE)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(self.0)?
            .write_all(data)
    }

    /// Removes the file, then the folder and the folder above it that it was the last file of, below `root`.
    pub(crate) fn remove(&self, root: &Path) -> io::Result<()> {
        fs::remove_file(self.0)?;
        for folder in self.0.ancestors().skip(1).take(2) {
            if folder != root && folder.is_dir() && fs::read_dir(folder)?.next().is_none()
            {
                fs::remove_dir(folder)?;
            }
        }
        Ok(())
    }

    /// Writes `data` to a temporary file beside the file, named `.status-…`, then renames it over the file: a reader
    /// sees the old content or the new. One that fails takes its temporary file with it, and a kill leaves at most that
    /// file, which only co writes.
    pub(crate) fn replace(&self, data: &[u8]) -> io::Result<()> {
        if let Some(folder) = self.0.parent() {
            fs::create_dir_all(folder)?;
        }
        let (spare, _) = beside(self.0, ".status-", data, MODE)?;
        spare.persist(self.0).map(drop).map_err(|error| error.error)
    }
}

/// The id git gives a file's content.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Blob(String);

impl Blob {
    /// The id of `data`; of a missing file, the zero id.
    pub(crate) fn of(data: Option<&[u8]>) -> Blob {
        let Some(data) = data else {
            return Blob("0".repeat(40));
        };
        let mut hasher = Sha1::new();
        hasher.update(format!("blob {}\0", data.len()));
        hasher.update(data);
        Blob(hex::encode(hasher.finalize()))
    }
}

impl From<&str> for Blob {
    /// The id as git prints it.
    fn from(id: &str) -> Blob {
        Blob(id.to_owned())
    }
}
