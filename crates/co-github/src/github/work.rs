//! What each part of the program costs while it works: its threads' processor time and what they asked of the system.

use std::{
    cell::{
        Cell,
        RefCell,
    },
    collections::BTreeMap,
    mem,
    ops::AddAssign,
    sync::Mutex,
    time::Duration,
};

use co_core::Whole as _;
use co_sys::{
    ThisThread,
    Used,
};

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

    /// Counts all that this thread does, from its start to its end, also where no part's work begins on it.
    pub fn of_this_thread() {
        BETWEEN.with(|_| ());
    }

    /// Counts the program that ended at `pid`, for whom nobody waited yet, and all that this thread used so far: a turn of a
    /// part may last for hours, and what it cost by then counts before it ends.
    pub fn ended(pid: u32) {
        Used::ended(pid);
        GOES_ON.with_borrow_mut(|work| match work {
            Some((part, since)) => *since = since.counts(part, 0),
            None => {
                let _ = BETWEEN.try_with(Between::counts);
            }
        });
    }
}

impl AddAssign for Work {
    fn add_assign(&mut self, other: Work) {
        self.turns += other.turns;
        self.own += other.own;
        self.used = self.used + other.used;
    }
}

/// What a thread has used.
#[derive(Clone, Copy)]
struct Spent {
    own: Duration,
    used: Used,
}

impl Spent {
    /// By this thread since it started.
    fn here() -> Spent {
        Spent {
            own: ThisThread::used(),
            used: Used::so_far(),
        }
    }

    /// Counts what this thread used after `self` for `part`, as so many `turns` of it; what it has used by now.
    fn counts(self, part: &Part, turns: u64) -> Spent {
        let now = Spent::here();
        let work = Work {
            turns,
            own: now.own.saturating_sub(self.own),
            used: now.used - self.used,
        };
        *DONE.lock().whole().entry(part.clone()).or_default() += work;
        now
    }
}

thread_local! {
    /// What this thread does between its parts' work.
    static BETWEEN: Between = Between {
        part: Part::of_rest(),
        since: Cell::new(Spent { own: Duration::ZERO, used: Used::default() }),
    };
    /// The part that this thread works for, and what the thread had used when that was last counted.
    static GOES_ON: RefCell<Option<(Part, Spent)>> = const { RefCell::new(None) };
}

/// A thread's time outside the work of its parts, from its start on: it counts for the part that the thread's name says,
/// once the next work begins and when the thread ends. A thread without a name counts it for the first part it works for.
struct Between {
    part: Part,
    /// What the thread had used when it was last counted.
    since: Cell<Spent>,
}

impl Between {
    fn counts(&self) -> Spent {
        let now = self.since.get().counts(&self.part, 0);
        self.since.set(now);
        now
    }
}

impl Drop for Between {
    fn drop(&mut self) {
        self.counts();
    }
}

/// Work of a part on this thread that goes on. Dropped, by a panic too, it is counted.
pub(crate) struct Working {
    turns: u64,
}

impl Working {
    /// What this thread does from now on for `part`, as so many `turns` of it.
    pub(crate) fn begins(part: Part, turns: u64) -> Working {
        let since = BETWEEN
            .try_with(Between::counts)
            .unwrap_or_else(|_| Spent::here());
        GOES_ON.set(Some((part, since)));
        Working { turns }
    }
}

impl Drop for Working {
    fn drop(&mut self) {
        let Some((part, since)) = GOES_ON.take() else {
            return;
        };
        let now = since.counts(&part, self.turns);
        // A thread that ends has counted its rest already.
        let _ = BETWEEN.try_with(|between| between.since.set(now));
    }
}
