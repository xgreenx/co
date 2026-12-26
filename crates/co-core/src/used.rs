//! What a thread asks of the system: the programs it starts and the files it reads and looks at.

use std::cell::Cell;
use std::ops::{Add, Sub};
use std::sync::atomic::{AtomicU64, Ordering};

/// What all threads of the process asked for, in the order of [`Used`]'s fields.
static WHOLE: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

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

    /// What the whole process has asked for since it began, each of its threads included.
    pub fn by_the_process() -> Used {
        let [programs, files, bytes, looks] = WHOLE.each_ref().map(|count| count.load(Ordering::Relaxed));
        Used {
            programs,
            files,
            bytes,
            looks,
        }
    }

    /// Counts a started program.
    pub(crate) fn program() {
        Used {
            programs: 1,
            ..Used::default()
        }
        .count();
    }

    /// Counts a file read whole, of `bytes`.
    pub fn file(bytes: usize) {
        Used {
            files: 1,
            bytes: bytes as u64,
            ..Used::default()
        }
        .count();
    }

    /// Counts `files` looked at.
    pub fn looks(files: usize) {
        Used {
            looks: files as u64,
            ..Used::default()
        }
        .count();
    }

    fn count(self) {
        USED.set(USED.get() + self);
        let more = [self.programs, self.files, self.bytes, self.looks];
        for (count, more) in WHOLE.iter().zip(more) {
            count.fetch_add(more, Ordering::Relaxed);
        }
    }
}

impl Add for Used {
    type Output = Used;

    fn add(self, more: Used) -> Used {
        Used {
            programs: self.programs + more.programs,
            files: self.files + more.files,
            bytes: self.bytes + more.bytes,
            looks: self.looks + more.looks,
        }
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
