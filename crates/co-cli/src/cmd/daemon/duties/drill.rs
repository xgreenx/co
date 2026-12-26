use co_core::Refusal;
use co_watch::drillwatch::DrillWatch;

use super::Starting;
use crate::cmd::daemon::common::Common;

impl Starting<'_> {
    /// Starts [`DrillWatch`].
    pub(crate) fn drill(&mut self) -> Result<(), Refusal> {
        let Common { daemon, .. } = self.common;
        self.start(DrillWatch::of(&daemon.home))
    }
}
