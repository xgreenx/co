//! What tells the time: the system's clock, or a test's.

use std::{
    thread,
    time::Duration,
};

use jiff::Timestamp;

/// A source of the current time.
pub trait Clock {
    /// Now.
    fn now(&self) -> Timestamp;

    /// Returns once `time` has passed by this clock.
    #[expect(
        clippy::disallowed_methods,
        reason = "the caller waits for the time itself"
    )]
    fn sleep(&self, time: Duration) {
        thread::sleep(time);
    }
}

/// The system's clock.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> Timestamp {
        Timestamp::now()
    }
}
