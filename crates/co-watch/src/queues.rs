//! `co queue` answered from what the daemon keeps of the open requests: it asks GitHub nothing.

use std::sync::Arc;

use co_core::daemon::Serves;
use co_core::{Refusal, StaffLimits};
use co_store::queue::{Queue, QueueRoute};
use co_store::store::ReadStore;

use crate::standings::OpenRequests;

/// The daemon's answer to [`QueueRoute`].
pub struct Queues {
    /// The store.
    pub store: Arc<ReadStore>,
    /// What GitHub last told of the open requests, which earlier verdicts count among it.
    pub standings: Arc<OpenRequests>,
    /// What the standing members never take.
    pub limits: StaffLimits,
}

impl Serves for Queues {
    type Route = QueueRoute;
    type Error = Refusal;

    fn serve(&self, (): ()) -> Result<Queue, Refusal> {
        let told = self.standings.told();
        if told.at().is_none() {
            return Err(Refusal::new("GitHub is still being read"));
        }
        Queue::read(&self.store, &self.limits, &mut told.carried()).map_err(|error| Refusal::new(error.to_string()))
    }
}
