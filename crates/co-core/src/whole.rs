//! What a lock guards, whichever thread panicked while it held it.

use std::sync::{
    LockResult,
    PoisonError,
};

/// The answer of a lock or of a wait on one.
pub trait Whole<G> {
    /// The guard, of a poisoned lock too: what our locks guard is whole after each statement, so a panic elsewhere
    /// spoils nothing.
    fn whole(self) -> G;
}

impl<G> Whole<G> for LockResult<G> {
    #[expect(
        clippy::disallowed_methods,
        reason = "the one place that takes a poisoned lock's guard"
    )]
    fn whole(self) -> G {
        self.unwrap_or_else(PoisonError::into_inner)
    }
}
