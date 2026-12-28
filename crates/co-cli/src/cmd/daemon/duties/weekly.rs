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
        let (staff, store) = (Arc::clone(staff), Arc::clone(daemon.store.reading()));
        self.start_live(&daemon.parts.weekly, move |schedules| {
            Some(WeeklyRuns::of(
                schedules.clone(),
                build.clone(),
                Arc::clone(&staff),
                Arc::clone(&store),
                queue.clone(),
            ))
        })
    }
}
