//! A command's way to the daemon for its writes of the store.

use std::time::Duration;

use co_core::daemon::{
    Socket,
    Unanswered,
    ask,
};
use co_review::hands::{
    Applied,
    WriteRoute,
};
use co_store::store::{
    Hand,
    Handed,
    StoreError,
    Way,
};

/// How long a write may wait for those before it: a queue of many takes seconds.
const APPLIED: Duration = Duration::from_secs(60);

/// Hands writes to the daemon at a socket.
pub(crate) struct ToDaemon(pub(crate) Socket);

impl Way for ToDaemon {
    /// Waits for a daemon that starts anew. One that stays away or is of another build takes nothing.
    fn hand(&self, handed: &Handed) -> Result<Hand, StoreError> {
        match ask::<WriteRoute>(&self.0, handed, APPLIED) {
            Ok(Applied::Took(hand)) => Ok(hand),
            Ok(Applied::Refused(why)) => Err(StoreError::NotTaken(why)),
            // The server refuses before a handler sees the ask, so nothing is written.
            Err(
                error @ (Unanswered::NotRunning
                | Unanswered::Deadline(_)
                | Unanswered::Refused(_)),
            ) => Err(StoreError::NotTaken(error.to_string())),
            Err(
                error @ (Unanswered::Lost | Unanswered::Late(_) | Unanswered::Garbled(_)),
            ) => Err(StoreError::Unheard(error.to_string())),
        }
    }
}
