use std::sync::Arc;

use co_core::{Build, Refusal};
use co_run::Runs as Queue;
use co_watch::weekly::WeeklyRuns;

use crate::cmd::daemon::common::Common;

use super::Starting;
use crate::cmd::daemon::BUILD;

impl Starting<'_> {
    /// Starts [`WeeklyRuns`].
    pub fn weekly(&mut self) -> Result<(), Refusal> {
        let Common { daemon, staff, .. } = self.common;
        let build = Build::at(daemon.main.join(BUILD));
        let queue = Queue::home(&daemon.home).map_err(|error| Refusal::new(format!("co daemon: {error}")))?;
        let weekly = WeeklyRuns::of(&build, Arc::clone(staff), Arc::clone(daemon.store.reading()), queue).map(Some);
        if let Some(weekly) = self.starts.part("the weekly runs are not told", weekly) {
            self.start(weekly)?;
        }
        Ok(())
    }
}
