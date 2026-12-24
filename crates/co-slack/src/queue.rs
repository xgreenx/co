//! The messages that wait for somebody to settle them, each from the moment it is due.

use std::sync::{Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

use crate::event::Heard;

/// A message on its way to be settled.
pub(crate) struct Due {
    at: Instant,
    /// The message.
    pub(crate) heard: Heard,
    /// How often it was tried.
    pub(crate) tries: u32,
}

/// Those that wait.
#[derive(Default)]
pub(crate) struct Dues {
    waiting: Mutex<Vec<Due>>,
    changed: Condvar,
}

impl Dues {
    /// Adds `heard`, tried `tries` times, due after `wait`.
    pub(crate) fn add(&self, heard: Heard, tries: u32, wait: Duration) {
        let due = Due {
            at: Instant::now() + wait,
            heard,
            tries,
        };
        self.waiting.lock().unwrap_or_else(PoisonError::into_inner).push(due);
        self.changed.notify_one();
    }

    /// The one that is due first, once it is.
    pub(crate) fn next(&self) -> Due {
        let mut waiting = self.waiting.lock().unwrap_or_else(PoisonError::into_inner);
        loop {
            let first = (0..waiting.len()).min_by_key(|&index| waiting[index].at);
            let now = Instant::now();
            waiting = match first {
                Some(first) if waiting[first].at <= now => return waiting.remove(first),
                Some(first) => {
                    let wait = waiting[first].at - now;
                    let (waiting, _) = self
                        .changed
                        .wait_timeout(waiting, wait)
                        .unwrap_or_else(PoisonError::into_inner);
                    waiting
                }
                None => self.changed.wait(waiting).unwrap_or_else(PoisonError::into_inner),
            };
        }
    }
}
