use std::sync::Arc;

use co_core::Refusal;
use co_watch::authorless::Authorless;

use crate::cmd::daemon::common::Common;

use super::Starting;

impl Starting<'_> {
    /// Starts [`Authorless`].
    pub fn authorless(&mut self) -> Result<(), Refusal> {
        let Common { daemon, staff, .. } = self.common;
        let authorless = Authorless {
            staff: Arc::clone(staff),
            sends: self.duties.sends.clone(),
            limits: daemon.limits()?,
            github: daemon.github(),
            known: daemon.known.clone(),
        };
        self.start(authorless)
    }
}
