//! What a scoped thread answered.

use std::{
    panic,
    thread::ScopedJoinHandle,
};

/// A scoped thread's answer, its panic going on in the thread that joins it.
pub trait ScopedAnswer<T> {
    /// The thread's answer once it ended.
    fn joined(self) -> T;
}

impl<T> ScopedAnswer<T> for ScopedJoinHandle<'_, T> {
    fn joined(self) -> T {
        self.join()
            .unwrap_or_else(|panicked| panic::resume_unwind(panicked))
    }
}
