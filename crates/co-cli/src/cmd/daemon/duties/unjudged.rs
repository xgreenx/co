use std::sync::Arc;

use co_core::Refusal;
use co_watch::unjudged::Unjudged;

use crate::cmd::daemon::common::Common;
use crate::cmd::daemon::present::Present;

use super::Starting;

impl Starting<'_> {
    /// Starts [`Unjudged`].
    pub fn unjudged(&mut self) -> Result<(), Refusal> {
        let Common { daemon, room, .. } = self.common;
        let unjudged = Unjudged {
            store: Arc::clone(daemon.store.reading()),
            sends: self.duties.sends.clone(),
            attendance: Present(daemon.standings(room, daemon.limits()?)),
        };
        self.start(unjudged)
    }
}
