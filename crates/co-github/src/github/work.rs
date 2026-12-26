//! What each part of the program costs while it works: its threads' processor time and what they asked of the system.

use std::collections::BTreeMap;
use std::mem;
use std::ops::AddAssign;
use std::sync::Mutex;
use std::time::Duration;

use co_core::Whole as _;
use co_sys::{ThisThread, Used};

use crate::github::counts::Part;

/// The parts' work since it was last taken.
static DONE: Mutex<BTreeMap<Part, Work>> = Mutex::new(BTreeMap::new());

/// What a part did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Work {
    /// How often it began.
    pub turns: u64,
    /// Its threads' processor time.
    pub own: Duration,
    /// What they asked of the system.
    pub used: Used,
}

impl Work {
    /// Each part's work since it was last taken; the count begins again.
    pub fn take() -> BTreeMap<Part, Work> {
        mem::take(&mut *DONE.lock().whole())
    }
}

impl AddAssign for Work {
    fn add_assign(&mut self, other: Work) {
        self.turns += other.turns;
        self.own += other.own;
        self.used = self.used + other.used;
    }
}

/// Work of a part on this thread that goes on. Dropped, by a panic too, it is counted.
pub(crate) struct Working {
    part: Part,
    turns: u64,
    own: Duration,
    used: Used,
}

impl Working {
    /// What this thread does from now on for `part`, as so many `turns` of it.
    pub(crate) fn begins(part: Part, turns: u64) -> Working {
        Working {
            part,
            turns,
            own: ThisThread::used(),
            used: Used::so_far(),
        }
    }
}

impl Drop for Working {
    fn drop(&mut self) {
        let work = Work {
            turns: self.turns,
            own: ThisThread::used().saturating_sub(self.own),
            used: Used::so_far() - self.used,
        };
        *DONE.lock().whole().entry(self.part.clone()).or_default() += work;
    }
}
