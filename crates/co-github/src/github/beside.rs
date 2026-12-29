//! Threads that work beside the one that started them, for the same part of the program.

use std::thread::{
    Scope,
    ScopedJoinHandle,
};

use crate::github::counts::Asker;

/// A scope that starts threads whose calls of GitHub count for the part that starts them, and for its reason.
pub trait Beside<'scope> {
    /// Starts `work` on a thread of its own.
    fn beside<T: Send + 'scope>(
        &'scope self,
        work: impl FnOnce() -> T + Send + 'scope,
    ) -> ScopedJoinHandle<'scope, T>;
}

impl<'scope> Beside<'scope> for Scope<'scope, '_> {
    fn beside<T: Send + 'scope>(
        &'scope self,
        work: impl FnOnce() -> T + Send + 'scope,
    ) -> ScopedJoinHandle<'scope, T> {
        let asker = Asker::here();
        self.spawn(move || asker.goes_on(work))
    }
}
