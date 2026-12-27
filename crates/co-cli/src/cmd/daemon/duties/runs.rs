use co_core::Refusal;
use co_watch::runwatch::Runs;

use super::Starting;
use crate::cmd::daemon::common::Common;

impl Starting<'_> {
    /// Starts [`Runs`]: a later change of the settings may name the first workflow.
    pub(crate) fn runs(&mut self) -> Result<(), Refusal> {
        let Common { daemon, .. } = self.common;
        self.start(Runs::new(daemon.parts.watched.clone(), daemon.github()))
    }
}
