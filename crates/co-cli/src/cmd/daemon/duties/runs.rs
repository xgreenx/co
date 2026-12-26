use co_core::Refusal;
use co_watch::runwatch::Runs;

use crate::cmd::daemon::common::Common;

use super::Starting;

impl Starting<'_> {
    /// Starts [`Runs`], where the settings name a workflow.
    pub fn runs(&mut self) -> Result<(), Refusal> {
        let Common { daemon, .. } = self.common;
        if !daemon.parts.runs.is_empty() {
            self.start(Runs::new(daemon.parts.runs.clone(), daemon.github()))?;
        }
        Ok(())
    }
}
