use std::sync::Arc;

use co_core::Refusal;
use co_watch::unjudged::Unjudged;

use super::Starting;
use crate::cmd::daemon::common::Common;

impl Starting<'_> {
    /// Starts [`Unjudged`].
    pub(crate) fn unjudged(&mut self) -> Result<(), Refusal> {
        let Common { daemon, .. } = self.common;
        let unjudged = Unjudged {
            store: Arc::clone(daemon.store.reading()),
            sends: self.duties.sends.clone(),
            attendance: self.present()?,
        };
        self.start(unjudged)
    }
}
