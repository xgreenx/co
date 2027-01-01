use std::sync::Arc;

use co_core::Refusal;
use co_watch::leftrows::LeftRows;

use super::Starting;
use crate::cmd::daemon::common::Common;

impl Starting<'_> {
    /// Starts [`LeftRows`].
    pub(crate) fn left_rows(&mut self) -> Result<(), Refusal> {
        let Common { daemon, staff, .. } = self.common;
        self.start(LeftRows {
            staff: Arc::clone(staff),
            settings: daemon.settings.clone(),
            store: Arc::clone(daemon.store.reading()),
            tried: Vec::new(),
        })
    }
}
