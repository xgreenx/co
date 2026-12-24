//! The connections a listener serves at once.

use std::sync::{Condvar, Mutex, PoisonError};

/// The connections being served, and the signal that one ended.
pub struct Slots {
    open: Mutex<usize>,
    freed: Condvar,
    max: usize,
}

impl Slots {
    /// Room for `max` connections.
    pub fn new(max: usize) -> Slots {
        Slots {
            open: Mutex::new(0),
            freed: Condvar::new(),
            max,
        }
    }

    /// A slot, once one is free, and whether that took a wait.
    pub fn take(&self) -> (Slot<'_>, bool) {
        let open = self.open.lock().unwrap_or_else(PoisonError::into_inner);
        let waited = *open >= self.max;
        let mut open = self
            .freed
            .wait_while(open, |open| *open >= self.max)
            .unwrap_or_else(PoisonError::into_inner);
        *open += 1;
        (Slot(self), waited)
    }

    /// A slot, where one is free now.
    pub fn free(&self) -> Option<Slot<'_>> {
        let mut open = self.open.lock().unwrap_or_else(PoisonError::into_inner);
        (*open < self.max).then(|| {
            *open += 1;
            Slot(self)
        })
    }
}

/// One of the slots, given back when dropped.
pub struct Slot<'s>(&'s Slots);

impl Drop for Slot<'_> {
    fn drop(&mut self) {
        *self.0.open.lock().unwrap_or_else(PoisonError::into_inner) -= 1;
        self.0.freed.notify_one();
    }
}
