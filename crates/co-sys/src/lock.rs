//! A lock on a file that one holder has at a time, in this process or another.

use std::{
    fs::{
        File,
        TryLockError,
    },
    io,
    os::unix::fs::OpenOptionsExt as _,
    path::Path,
    sync::mpsc,
    thread,
    time::Duration,
};

use rustix::io::{
    FdFlags,
    fcntl_setfd,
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

    /// [`FileLock::open`], for no longer than `most`; none where another holder has it for all of that. Whoever gives up leaves
    /// a thread that lets the lock go as it gets it.
    pub fn open_within(path: &Path, most: Duration) -> io::Result<Option<FileLock>> {
        if let Some(lock) = FileLock::try_open(path)? {
            return Ok(Some(lock));
        }
        let (gives, comes) = mpsc::channel();
        let path = path.to_owned();
        let named = thread::Builder::new().name("co lock's wait".to_owned());
        named.spawn(move || gives.send(FileLock::open(&path)).ok())?;
        comes.recv_timeout(most).ok().transpose()
    }

    /// The file at `path`, made when missing; an error where a link stands there, which could name any other file.
    fn made(path: &Path) -> io::Result<File> {
        File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .custom_flags(libc::O_NOFOLLOW)
            .open(path)
    }

    /// The lock of `file`; none while another holder has it.
    pub fn try_of(file: File) -> io::Result<Option<FileLock>> {
        match file.try_lock() {
            Ok(()) => Ok(Some(FileLock(file))),
            Err(TryLockError::WouldBlock) => Ok(None),
            Err(TryLockError::Error(error)) => Err(error),
        }
    }

    /// Keeps the lock for the program that this process becomes, and for what that one starts: it ends with the last of them.
    pub fn outlives_this(&self) -> io::Result<()> {
        Ok(fcntl_setfd(&self.0, FdFlags::empty())?)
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
