use co_core::Refusal;

use super::Starting;
use crate::cmd::daemon::BUILD;
use crate::cmd::daemon::common::Common;
use crate::cmd::daemon::gaps::LockGaps;

impl Starting<'_> {
    /// Starts [`LockGaps`].
    pub(crate) fn lock_gaps(&mut self) -> Result<(), Refusal> {
        let Common { daemon, .. } = self.common;
        self.start(LockGaps {
            build: daemon.main.join(BUILD),
            home: daemon.home.clone(),
            state: daemon.home.state_dir(&daemon.id),
            looked: None,
        })
    }
}
