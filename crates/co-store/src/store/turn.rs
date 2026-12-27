//! The store lock and the count of its holders, by which a write tells whether what it saw before it took the lock still
//! holds.

use std::{
    fs::{
        File,
        OpenOptions,
    },
    io::{
        self,
        Read as _,
    },
    os::unix::fs::FileExt as _,
    path::Path,
};

use co_core::IfThere as _;

/// The file of the store lock, in the store's folder. It holds a number that each holder raises twice: once it has the
/// lock, and once the store is whole again. An odd one says that a write is at work, or was cut.
pub(crate) const LOCK: &str = ".lock";

/// The number that the lock's file holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Turn(u64);

impl Turn {
    /// The number in `lock`; none where it holds none that reads.
    fn of(mut lock: &File) -> io::Result<Option<Turn>> {
        let mut text = Vec::new();
        lock.read_to_end(&mut text)?;
        let text = String::from_utf8(text).ok();
        Ok(text.and_then(|text| text.trim().parse().ok()).map(Turn))
    }

    /// Whether the store was whole at this number: no write was at work, and none was cut.
    pub(crate) fn is_whole(self) -> bool {
        self.0.is_multiple_of(2)
    }

    /// The number in the lock's file at `path`, read without the lock; none where it holds none that reads.
    pub(crate) fn at(path: &Path) -> io::Result<Option<Turn>> {
        let Some(lock) = File::open(path).if_there()? else {
            return Ok(None);
        };
        Turn::of(&lock)
    }

    /// The number in the lock's file at `path` once no write is at work; none where it holds none that reads.
    pub(crate) fn after_the_write(path: &Path) -> io::Result<Option<Turn>> {
        let Some(lock) = File::open(path).if_there()? else {
            return Ok(None);
        };
        lock.lock_shared()?;
        Turn::of(&lock)
    }

    /// Takes the lock at `path` and raises its number; the lock, the number it stood at and the one it stands at now.
    /// The lock is a `flock`, so a git that inherited it keeps it after its writer is killed. Its file is closed and never
    /// unlocked: an unlock would free the store under a git the writer gave up on.
    pub(crate) fn take(path: &Path) -> io::Result<(File, Option<Turn>, Turn)> {
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path)?;
        lock.lock()?;
        let before = Turn::of(&lock)?;
        let turn = match before {
            // The next odd one.
            Some(Turn(before)) => Turn(before.wrapping_add(1) | 1),
            None => {
                lock.set_len(0)?;
                Turn(1)
            }
        };
        turn.put(&lock)?;
        Ok((lock, before, turn))
    }

    /// Raises the number once more, and answers it: the store is whole again.
    pub(crate) fn end(self, lock: &File) -> io::Result<Turn> {
        let whole = Turn(self.0.wrapping_add(1));
        whole.put(lock)?;
        Ok(whole)
    }

    /// Writes the number over the smaller one that `lock` holds.
    fn put(self, lock: &File) -> io::Result<()> {
        lock.write_all_at(format!("{}\n", self.0).as_bytes(), 0)
    }
}
