use std::sync::Arc;

use co_core::Refusal;
use co_watch::reminders::DueReminders;

use super::Starting;
use crate::cmd::daemon::common::Common;

impl Starting<'_> {
    /// Starts [`DueReminders`].
    pub(crate) fn reminders(&mut self) -> Result<(), Refusal> {
        let Common { daemon, .. } = self.common;
        self.start(DueReminders {
            store: Arc::clone(daemon.store.reading()),
        })
    }
}
