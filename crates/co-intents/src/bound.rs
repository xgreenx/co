//! Where a check ends, whatever it asks.

use std::{
    cell::Cell,
    time::{
        Duration,
        Instant,
    },
};

/// How far one check goes, over both ends of a change too. What it has not reached by then is not known, and the answer says so.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bound {
    /// How many steps of work it may take, the same on each machine. A look at a value is one and stays in memory, with
    /// 2 kB in the middle.
    pub steps: usize,
    /// How long it may take, for a machine that is too slow for the steps. An answer that this cuts is not finished.
    pub time: Duration,
}

impl Default for Bound {
    /// Less than 2 GB, and 20 seconds.
    fn default() -> Self {
        Self {
            steps: 400_000,
            time: Duration::from_secs(20),
        }
    }
}

/// What is left of a bound while a check runs, for all that it asks.
pub(crate) struct Left {
    steps: Cell<usize>,
    time: Duration,
    since: Instant,
    late: Cell<bool>,
}

impl Left {
    /// Why something is not known behind the bound.
    pub(crate) const WHY: &str =
        "the check ended at its bound before this was worked out";

    pub(crate) fn of(bound: Bound) -> Self {
        Self {
            steps: Cell::new(bound.steps),
            time: bound.time,
            since: Instant::now(),
            late: Cell::new(false),
        }
    }

    pub(crate) fn take(&self, steps: usize) {
        self.steps.set(self.steps.get().saturating_sub(steps));
    }

    /// Whether the time ended the check before its steps did.
    pub(crate) fn is_late(&self) -> bool {
        self.late.get()
    }

    pub(crate) fn is_over(&self) -> bool {
        if self.steps.get() > 0 && self.since.elapsed() >= self.time {
            self.late.set(true);
        }
        self.steps.get() == 0 || self.late.get()
    }
}
