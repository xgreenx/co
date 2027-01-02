//! Where a check ends, whatever it asks.

use std::{
    cell::Cell,
    time::{
        Duration,
        Instant,
    },
};

/// How far one check goes. What it has not reached by then is not known, and the answer says so.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bound {
    /// How many looks at a value it may take: each one stays in memory, with 2 kB in the middle.
    pub looks: usize,
    /// How long it may take.
    pub time: Duration,
}

impl Default for Bound {
    /// 20 seconds, and less than 2 GB.
    fn default() -> Self {
        Self {
            looks: 400_000,
            time: Duration::from_secs(20),
        }
    }
}

/// What is left of a bound while a check runs, for all that it asks.
pub(crate) struct Left {
    looks: Cell<usize>,
    time: Duration,
    since: Instant,
}

impl Left {
    /// Why something is not known behind the bound.
    pub(crate) const WHY: &str =
        "the check ended at its bound before this was worked out";

    pub(crate) fn of(bound: Bound) -> Self {
        Self {
            looks: Cell::new(bound.looks),
            time: bound.time,
            since: Instant::now(),
        }
    }

    pub(crate) fn take_look(&self) {
        self.looks.set(self.looks.get().saturating_sub(1));
    }

    pub(crate) fn is_late(&self) -> bool {
        self.since.elapsed() >= self.time
    }

    pub(crate) fn is_over(&self) -> bool {
        self.looks.get() == 0 || self.is_late()
    }
}
