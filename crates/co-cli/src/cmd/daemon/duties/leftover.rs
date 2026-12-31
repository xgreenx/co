use std::sync::Arc;

use co_core::{
    ChangeName,
    Refusal,
    TaskId,
};
use co_store::task::TookFindings;
use co_watch::leftover::{
    LeftoverDuty,
    WritesLeftover,
};

use super::Starting;
use crate::cmd::daemon::{
    common::Common,
    pressing::LiveLooks,
};

/// Writes the rows as the daemon.
struct LiveLeftover(LiveLooks);

impl WritesLeftover for LiveLeftover {
    fn write(
        &self,
        task: &TaskId,
        change: &ChangeName,
    ) -> Result<Vec<TookFindings>, Refusal> {
        let set = self.0.settings();
        Ok(self.0.company(&set).leave_over(task, change)?)
    }
}

impl Starting<'_> {
    /// Starts [`LeftoverDuty`].
    pub(crate) fn leftover(&mut self) -> Result<(), Refusal> {
        let Common {
            daemon,
            staff,
            room,
            ..
        } = self.common;
        let leftover = LeftoverDuty {
            staff: Arc::clone(staff),
            sends: self.duties.sends.clone(),
            writer: LiveLeftover(daemon.offers(room, staff).looks),
            tried: Vec::new(),
        };
        self.start(leftover)
    }
}
