use co_core::Refusal;
use co_watch::drillwatch::DrillWatch;

use crate::cmd::daemon::common::Common;

use super::Starting;

impl Starting<'_> {
    /// Starts [`DrillWatch`].
    pub fn drill(&mut self) -> Result<(), Refusal> {
        let Common { daemon, .. } = self.common;
        self.start(DrillWatch::of(&daemon.home))
    }
}
