use std::sync::Arc;

use co_core::Refusal;
use co_watch::published::Releases;

use super::Starting;
use crate::cmd::daemon::common::Common;

impl Starting<'_> {
    /// Starts [`Releases`].
    pub fn releases(&mut self) -> Result<(), Refusal> {
        let Common { daemon, room, .. } = self.common;
        self.start(Releases {
            store: daemon.store.clone(),
            github: daemon.github(),
            room: Arc::clone(room),
            routing: daemon.settings.now().config.routing.clone(),
        })
    }
}
