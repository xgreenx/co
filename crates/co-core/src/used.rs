//! What a thread asks of the system: the programs it starts and the files it reads and looks at.

use std::cell::Cell;
use std::ops::Sub;

thread_local! {
    static USED: Cell<Used> = const { Cell::new(Used { programs: 0, files: 0, bytes: 0, looks: 0 }) };
}

/// What one thread asked of the system. A thread it starts counts for itself.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Used {
    /// The programs it started.
    pub programs: u64,
    /// The store's files it read.
    pub files: u64,
    /// The bytes of those files.
    pub bytes: u64,
    /// The files whose size and time it asked for to learn whether they changed.
    pub looks: u64,
}

impl Used {
    /// What this thread has asked for since it began.
    pub fn so_far() -> Used {
        USED.get()
    }

    /// Counts a started program.
    pub(crate) fn program() {
        Used::add(|used| used.programs += 1);
    }

    /// Counts a file read whole, of `bytes`.
    pub fn file(bytes: usize) {
        Used::add(|used| {
            used.files += 1;
            used.bytes += bytes as u64;
        });
    }

    /// Counts `files` looked at.
    pub fn looks(files: usize) {
        Used::add(|used| used.looks += files as u64);
    }

    fn add(more: impl FnOnce(&mut Used)) {
        let mut used = USED.get();
        more(&mut used);
        USED.set(used);
    }
}

impl Sub for Used {
    type Output = Used;

    /// What was asked for after `before`, an earlier count of the same thread.
    fn sub(self, before: Used) -> Used {
        Used {
            programs: self.programs - before.programs,
            files: self.files - before.files,
            bytes: self.bytes - before.bytes,
            looks: self.looks - before.looks,
        }
    }
}
