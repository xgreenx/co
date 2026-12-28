//! A lock on a file that one holder has at a time, in this process or another, or that several share.

use std::{
    fs::{
        File,
        TryLockError,
    },
    io,
    path::Path,
};

/// The lock of a file, held until this is dropped or the process ends.
#[derive(Debug)]
pub struct FileLock(File);

impl FileLock {
    /// The lock of the file at `path`, which is made when missing, once no other holder has it.
    pub fn open(path: &Path) -> io::Result<FileLock> {
        let file = FileLock::made(path)?;
        file.lock()?;
        Ok(FileLock(file))
    }

    /// The lock of the file at `path`, which is made when missing; none while another holder has it.
    pub fn try_open(path: &Path) -> io::Result<Option<FileLock>> {
        FileLock::made(path).and_then(FileLock::try_of)
    }

    /// A share of the lock of the file at `path`, which is made when missing: many hold one at a time, and beside them nobody
    /// has the whole. None while another holder has that.
    pub fn try_share(path: &Path) -> io::Result<Option<FileLock>> {
        let file = FileLock::made(path)?;
        let tried = file.try_lock_shared();
        FileLock::held(file, tried)
    }

    /// The file at `path`, made when missing.
    fn made(path: &Path) -> io::Result<File> {
        File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(path)
    }

    /// The lock of `file`; none while another holder has it.
    pub fn try_of(file: File) -> io::Result<Option<FileLock>> {
        let tried = file.try_lock();
        FileLock::held(file, tried)
    }

    /// The lock that `tried` gave on `file`; none where another holder kept it.
    fn held(file: File, tried: Result<(), TryLockError>) -> io::Result<Option<FileLock>> {
        match tried {
            Ok(()) => Ok(Some(FileLock(file))),
            Err(TryLockError::WouldBlock) => Ok(None),
            Err(TryLockError::Error(error)) => Err(error),
        }
    }

    /// The locked file; a copy of its descriptor in a child does not keep the lock past this.
    pub fn file(&self) -> &File {
        &self.0
    }
}

impl Drop for FileLock {
    /// Closing the file would not do: a child that another thread starts holds a copy of it until it runs its program,
    /// and the next holder would be refused for as long. A failed unlock leaves the lock to that close.
    fn drop(&mut self) {
        drop(self.0.unlock());
    }
}
