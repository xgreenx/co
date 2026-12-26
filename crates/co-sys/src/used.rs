//! What a thread, and the whole process, ask of the system: the programs they start and what those cost, and the files
//! they read and look at; and how often they count the verdicts on a request, which can ask for all of these.

use std::{
    cell::Cell,
    ops::{
        Add,
        Sub,
    },
    sync::Mutex,
    time::Duration,
};

use crate::process::Process;

thread_local! {
    static THREAD: Cell<Used> = const { Cell::new(Used::NOTHING) };
}

static PROCESS: Mutex<Used> = Mutex::new(Used::NOTHING);

/// What was asked of the system.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Used {
    /// The programs that were started and ended.
    pub programs: u64,
    /// The programs' processor time, with that of the ones they started.
    pub children: Duration,
    /// The bytes the programs read from a disk.
    pub children_read: u64,
    /// The files of the store and of the queue that were read.
    pub files: u64,
    /// The bytes of those files.
    pub bytes: u64,
    /// The files whose size and time were asked for to learn whether they changed.
    pub looks: u64,
    /// How often the verdicts on a request were gone through for those that count.
    pub tallies: u64,
}

impl Used {
    const NOTHING: Used = Used {
        programs: 0,
        children: Duration::ZERO,
        children_read: 0,
        files: 0,
        bytes: 0,
        looks: 0,
        tallies: 0,
    };

    /// What this thread has asked for since it began. A thread it starts counts for itself.
    pub fn so_far() -> Used {
        THREAD.get()
    }

    /// Counts for this thread too what a thread that it started used: the process has counted that already.
    pub fn takes_on(used: Used) {
        THREAD.set(THREAD.get() + used);
    }

    /// What all threads of the process have asked for since it began.
    pub fn by_the_process() -> Used {
        PROCESS.lock().map(|used| *used).unwrap_or_default()
    }

    /// Counts the program that ended at `pid` and that nobody waited for yet.
    pub fn ended(pid: u32) {
        let spent = Process(pid.cast_signed()).spent().unwrap_or_default();
        Used::add(|used| {
            used.programs += 1;
            used.children += spent.own + spent.children;
            used.children_read += spent.read;
        });
    }

    /// Counts a file of the store or of the queue read whole, of `bytes`.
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

    /// Counts one time that the verdicts on a request are gone through.
    pub fn tally() {
        Used::add(|used| used.tallies += 1);
    }

    fn add(more: impl Fn(&mut Used)) {
        let mut thread = THREAD.get();
        more(&mut thread);
        THREAD.set(thread);
        // Nothing panics while it is held.
        if let Ok(mut process) = PROCESS.lock() {
            more(&mut process);
        }
    }
}

impl Sub for Used {
    type Output = Used;

    /// What was asked for after `before`, an earlier count of the same thread or of the process.
    fn sub(self, before: Used) -> Used {
        Used {
            programs: self.programs - before.programs,
            children: self.children - before.children,
            children_read: self.children_read - before.children_read,
            files: self.files - before.files,
            bytes: self.bytes - before.bytes,
            looks: self.looks - before.looks,
            tallies: self.tallies - before.tallies,
        }
    }
}

impl Add for Used {
    type Output = Used;

    fn add(self, other: Used) -> Used {
        Used {
            programs: self.programs + other.programs,
            children: self.children + other.children,
            children_read: self.children_read + other.children_read,
            files: self.files + other.files,
            bytes: self.bytes + other.bytes,
            looks: self.looks + other.looks,
            tallies: self.tallies + other.tallies,
        }
    }
}
