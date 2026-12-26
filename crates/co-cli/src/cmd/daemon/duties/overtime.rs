use std::sync::Arc;

use co_core::{Build, Refusal};
use co_run::Runs as Queue;
use co_watch::overtime::Overtime;

use crate::cmd::daemon::common::Common;

use super::Starting;
use crate::cmd::daemon::BUILD;

impl Starting<'_> {
    /// Starts [`Overtime`].
    pub fn overtime(&mut self) -> Result<(), Refusal> {
        let Common { daemon, room, .. } = self.common;
        let build = Build::at(daemon.main.join(BUILD));
        let overtime = Overtime {
            store: Arc::clone(daemon.store.reading()),
            room: Arc::clone(room),
            runs: Queue::home(&daemon.home).map_err(|error| Refusal::new(format!("co daemon: {error}")))?,
            build,
        };
        self.start(overtime)
    }
}
