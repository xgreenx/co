use co_core::Refusal;

use crate::cmd::daemon::common::Common;

use super::Starting;

impl Starting<'_> {
    /// Starts what [`Daemon::resolved`] gives.
    pub fn resolved(&mut self) -> Result<(), Refusal> {
        let Common {
            daemon, room, staff, ..
        } = self.common;
        self.start(daemon.resolved(room, staff))
    }
}
