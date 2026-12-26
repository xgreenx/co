use std::sync::Arc;

use co_core::Refusal;
use co_watch::lastmerge::LastMerge;

use super::Starting;
use crate::cmd::daemon::common::Common;

impl Starting<'_> {
    /// Starts [`LastMerge`].
    pub(crate) fn last_merge(&mut self) -> Result<(), Refusal> {
        let Common {
            daemon,
            staff,
            program,
            room,
            ..
        } = self.common;
        let last = LastMerge::new(
            Arc::clone(staff),
            self.duties.sends.clone(),
            daemon.github(),
            program.clone(),
            daemon.offers(room, staff),
        );
        self.start(last)
    }
}
