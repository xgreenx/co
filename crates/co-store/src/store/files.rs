//! The store's files on disk: read and written through folders that are no links, without waiting on a pipe, replaced
//! whole. A folder is held open while its file is reached, so one that a link takes the place of meanwhile leads nowhere.

use std::{
    ffi::OsStr,
    fs::{
        self,
        File,
    },
    io::{
        self,
        Read,
    },
    path::Path,
};

use co_sys::{
    PlainFolder,
    Used,
};
use sha1::{
    Digest,
    Sha1,
};

/// How the name of a file begins that is to take a store file's place.
const SPARE: &str = ".status-";

/// A file of the store.
pub(crate) struct OnDisk<'p> {
    /// The store's folder, which may be reached through a link.
    pub(crate) root: &'p Path,
    /// The file's path below it.
    pub(crate) path: &'p Path,
}

impl OnDisk<'_> {
    /// The folder of the file below the root, and the file's name.
    fn parts(&self) -> io::Result<(&Path, &OsStr)> {
        let name = self.path.file_name();
        let parts = self.path.parent().zip(name);
        parts.ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "a file needs a name")
        })
    }

    fn made(&self) -> io::Result<(PlainFolder, &OsStr)> {
        let (folder, name) = self.parts()?;
        fs::create_dir_all(self.root)?;
        Ok((PlainFolder::made_below(self.root, folder)?, name))
    }

    /// The file opened to read; none when it is missing, a link, behind a file or a link, or no regular file, as a named
    /// pipe nobody writes to.
    pub(crate) fn open(&self) -> io::Result<Option<File>> {
        let (folder, name) = self.parts()?;
        match PlainFolder::below(self.root, folder)
            .and_then(|folder| folder.open_plain(name))
        {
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
        let (folder, name) = self.made()?;
        folder.append(name, data)
    }

    /// Cuts the file to `length` bytes.
    pub(crate) fn cut(&self, length: u64) -> io::Result<()> {
        let (folder, name) = self.parts()?;
        PlainFolder::below(self.root, folder)?.cut(name, length)
    }

    /// Removes the file, then the folder and the folder above it that it was the last file of, below the root.
    pub(crate) fn remove(&self) -> io::Result<()> {
        let (folder, name) = self.parts()?;
        PlainFolder::below(self.root, folder)?.remove(name)?;
        for folder in folder.ancestors().take(2) {
            let Some((above, name)) = folder.parent().zip(folder.file_name()) else {
                break;
            };
            if !PlainFolder::below(self.root, above)?.remove_empty(name)? {
                break;
            }
        }
        Ok(())
    }

    /// Writes `data` to a temporary file beside the file, named `.status-…`, then renames it over the file: a reader
    /// sees the old content or the new. One that fails takes its temporary file with it, and a kill leaves at most that
    /// file, which only co writes.
    pub(crate) fn replace(&self, data: &[u8]) -> io::Result<()> {
        let (folder, name) = self.made()?;
        folder.replace(name, SPARE, data)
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
