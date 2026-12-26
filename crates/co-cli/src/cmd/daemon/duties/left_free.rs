use co_core::Refusal;

use crate::cmd::daemon::common::Common;

use super::Starting;

impl Starting<'_> {
    /// Starts what [`Daemon::left_free`] gives.
    pub fn left_free(&mut self) -> Result<(), Refusal> {
        let Common {
            daemon, room, staff, ..
        } = self.common;
        self.start(daemon.left_free(room, staff))
    }
}
