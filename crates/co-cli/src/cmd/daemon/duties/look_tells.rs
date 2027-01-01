use std::sync::Arc;

use co_core::Refusal;
use co_watch::looktells::LookTells;

use super::Starting;
use crate::cmd::daemon::common::Common;

impl Starting<'_> {
    /// Starts [`LookTells`].
    pub(crate) fn look_tells(&mut self) -> Result<(), Refusal> {
        let Common { daemon, staff, .. } = self.common;
        self.start(LookTells {
            staff: Arc::clone(staff),
            sends: self.duties.sends.clone(),
            store: Arc::clone(daemon.store.reading()),
        })
    }
}
