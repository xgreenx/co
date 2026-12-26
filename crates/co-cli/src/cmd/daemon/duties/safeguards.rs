use std::sync::Arc;

use co_core::Refusal;
use co_watch::safeguards::Safeguards;

use crate::cmd::daemon::common::Common;
use crate::cmd::daemon::staffed::StoreStaffed;

use super::Starting;

impl Starting<'_> {
    /// Starts [`Safeguards`].
    pub fn safeguards(&mut self) -> Result<(), Refusal> {
        let Common { daemon, staff, .. } = self.common;
        let staff = StoreStaffed::of(&daemon.home, Arc::clone(staff), Arc::clone(daemon.store.reading()));
        self.start(Safeguards { staff })
    }
}
