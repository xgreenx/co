//! Clocks a test holds: one that stands, one the test moves.

use std::{
    ops::AddAssign,
    sync::{
        Arc,
        Mutex,
        MutexGuard,
    },
};

use co_core::{
    Clock,
    Whole as _,
};
use jiff::Timestamp;

/// A clock that stands at its moment.
#[derive(Clone, Copy, Debug)]
pub struct StoppedAt(pub Timestamp);

impl Clock for StoppedAt {
    fn now(&self) -> Timestamp {
        self.0
    }
}

/// A clock the test moves; its clones move with it.
#[derive(Clone, Debug)]
pub struct Hands(Arc<Mutex<Timestamp>>);

impl Hands {
    /// The clock at `now`.
    pub fn at(now: Timestamp) -> Hands {
        Hands(Arc::new(Mutex::new(now)))
    }

    /// Sets it to `now`, earlier or later.
    pub fn set(&self, now: Timestamp) {
        *self.hold() = now;
    }

    /// Moves it on by `time`.
    pub fn pass<T>(&self, time: T)
    where
        Timestamp: AddAssign<T>,
    {
        *self.hold() += time;
    }

    fn hold(&self) -> MutexGuard<'_, Timestamp> {
        self.0.lock().whole()
    }
}

impl Clock for Hands {
    fn now(&self) -> Timestamp {
        *self.hold()
    }
}
