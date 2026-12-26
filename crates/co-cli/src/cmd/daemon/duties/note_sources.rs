use co_core::Refusal;
use co_watch::notesources::NoteSources;

use super::Starting;
use crate::cmd::daemon::common::Common;

impl Starting<'_> {
    /// Starts [`NoteSources`].
    pub(crate) fn note_sources(&mut self) -> Result<(), Refusal> {
        let Common { daemon, .. } = self.common;
        self.start(NoteSources {
            store: daemon.store.clone(),
            github: daemon.github(),
            approvals: daemon.config.approvals.clone(),
        })
    }
}
