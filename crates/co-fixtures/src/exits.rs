//! A wait for a child's end that has a limit.

use std::{
    process::{
        Child,
        ExitStatus,
    },
    time::Duration,
};

use co_core::Exited;

/// Waits for a child's end, at most so long.
pub trait ExitsWithin {
    /// Its status once it ended by itself; none when it still runs after `limit`. Its input stays open meanwhile, where
    /// `Child::wait` closes it first.
    fn exits_within(&mut self, limit: Duration) -> Option<ExitStatus>;
}

impl ExitsWithin for Child {
    #[track_caller]
    fn exits_within(&mut self, limit: Duration) -> Option<ExitStatus> {
        let _seen = Exited::watch(self).within(limit).ok()?;
        Some(self.wait().expect("the child is the test's own"))
    }
}
