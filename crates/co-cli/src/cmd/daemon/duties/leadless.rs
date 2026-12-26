use std::sync::Arc;

use co_core::Refusal;
use co_watch::leadless::Leadless;

use crate::cmd::daemon::common::Common;

use super::Starting;

impl Starting<'_> {
    /// Starts [`Leadless`].
    pub fn leadless(&mut self) -> Result<(), Refusal> {
        let Common { daemon, room, .. } = self.common;
        let leadless = Leadless {
            store: Arc::clone(daemon.store.reading()),
            room: Arc::clone(room),
        };
        self.start(leadless)
    }
}
