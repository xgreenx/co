use co_core::Refusal;

use super::Starting;
use crate::cmd::daemon::common::Common;

impl Starting<'_> {
    /// Starts what [`Daemon::resolved`] gives.
    pub(crate) fn resolved(&mut self) -> Result<(), Refusal> {
        let Common {
            daemon,
            room,
            staff,
            ..
        } = self.common;
        self.start(daemon.resolved(room, staff))
    }
}
