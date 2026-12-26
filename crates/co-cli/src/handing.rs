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
    /// None where no daemon runs, where the one that does takes no writes or is of another build, and where it can't name
    /// this process a member: the command then writes by itself, under the same lock.
    fn hand(&self, handed: &Handed) -> Result<Option<Hand>, StoreError> {
        match ask::<WriteRoute>(&self.0, handed, APPLIED) {
            Ok(Applied::Took(hand)) => Ok(Some(hand)),
            Ok(Applied::Refused(why)) => Err(StoreError::NotTaken(why)),
            Ok(Applied::Nobody(why)) => {
                tracing::debug!(why, "co: the write goes by itself");
                Ok(None)
            }
            // The server refuses before a handler sees the ask, so nothing is written.
            Err(
                Unanswered::NotRunning | Unanswered::Deadline(_) | Unanswered::Refused(_),
            ) => Ok(None),
            Err(
                error @ (Unanswered::Lost | Unanswered::Late(_) | Unanswered::Garbled(_)),
            ) => Err(StoreError::Unheard(error.to_string())),
        }
    }
}
