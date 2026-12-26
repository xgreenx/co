use std::sync::Arc;

use co_core::Refusal;

use super::Starting;
use crate::cmd::daemon::BUILD;
use crate::cmd::daemon::common::Common;
use crate::cmd::daemon::locked::LockedSessions;

impl Starting<'_> {
    /// Starts [`LockedSessions`].
    pub(crate) fn locked(&mut self) -> Result<(), Refusal> {
        let Common { daemon, staff, .. } = self.common;
        let locked = LockedSessions {
            build: daemon.main.join(BUILD),
            home: daemon.home.clone(),
            staff: Arc::clone(staff),
        };
        self.start(locked)
    }
}
