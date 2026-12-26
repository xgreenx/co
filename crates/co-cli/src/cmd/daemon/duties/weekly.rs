use std::sync::Arc;

use co_core::{
    Build,
    Refusal,
};
use co_watch::weekly::WeeklyRuns;

use super::Starting;
use crate::cmd::daemon::{
    BUILD,
    common::Common,
};

impl Starting<'_> {
    /// Starts [`WeeklyRuns`].
    pub(crate) fn weekly(&mut self) -> Result<(), Refusal> {
        let Common { daemon, staff, .. } = self.common;
        let build = Build::at(daemon.main.join(BUILD));
        let queue = self.queue()?;
        let weekly = WeeklyRuns::of(
            &build,
            Arc::clone(staff),
            Arc::clone(daemon.store.reading()),
            queue,
        )
        .map(Some);
        if let Some(weekly) = self.starts.part("the weekly runs are not told", weekly) {
            self.start(weekly)?;
        }
        Ok(())
    }
}
