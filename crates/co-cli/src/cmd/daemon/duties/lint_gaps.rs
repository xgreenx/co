use std::sync::Arc;

use co_core::Refusal;
use co_watch::lint_gaps::LintGaps;

use super::Starting;
use crate::cmd::daemon::common::Common;

impl Starting<'_> {
    /// Starts [`LintGaps`].
    pub(crate) fn lint_gaps(&mut self) -> Result<(), Refusal> {
        let Common { daemon, staff, .. } = self.common;
        self.start(LintGaps {
            looks: daemon.head_looks.clone(),
            staff: Arc::clone(staff),
            settings: daemon.settings.clone(),
        })
    }
}
