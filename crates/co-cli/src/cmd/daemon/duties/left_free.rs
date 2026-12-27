use co_core::Refusal;

use super::Starting;
use crate::cmd::daemon::common::Common;

impl Starting<'_> {
    /// Starts what [`Daemon::left_free`] gives.
    pub(crate) fn left_free(&mut self) -> Result<(), Refusal> {
        let Common {
            daemon,
            room,
            staff,
            ..
        } = self.common;
        self.start(daemon.left_free(room, staff))
    }
}
