//! How many asks a route holds back at once: each holds a thread of the daemon.

use std::sync::atomic::{
    AtomicUsize,
    Ordering,
};

use thiserror::Error;

/// One ask's place among those that wait, given back when it is dropped.
#[derive(Debug)]
pub struct HeldAsk<'w>(&'w AtomicUsize);

/// As many wait as a route holds back at once.
#[derive(Debug, Error, PartialEq, Eq)]
#[error("{most} asks wait already; ask again once one ended")]
pub struct AllWait {
    /// How many.
    pub most: usize,
}

impl HeldAsk<'_> {
    /// A place of those that `waiting` counts, while fewer than `most` are taken.
    pub fn of(waiting: &AtomicUsize, most: usize) -> Result<HeldAsk<'_>, AllWait> {
        waiting
            .try_update(Ordering::SeqCst, Ordering::SeqCst, |taken| {
                (taken < most).then_some(taken + 1)
            })
            .map(|_| HeldAsk(waiting))
            .map_err(|_| AllWait { most })
    }
}

impl Drop for HeldAsk<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}
