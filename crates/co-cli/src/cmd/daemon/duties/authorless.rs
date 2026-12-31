use std::sync::Arc;

use co_core::Refusal;
use co_watch::authorless::Authorless;

use super::Starting;
use crate::cmd::daemon::common::Common;

impl Starting<'_> {
    /// Starts [`Authorless`].
    pub(crate) fn authorless(&mut self) -> Result<(), Refusal> {
        let Common { daemon, staff, .. } = self.common;
        let authorless = Authorless {
            staff: Arc::clone(staff),
            sends: self.duties.sends.clone(),
            settings: daemon.settings.clone(),
            turns: self.common.tells_carried(),
            github: daemon.github(),
            known: daemon.known.clone(),
            unread: false,
        };
        self.start(authorless)
    }
}
