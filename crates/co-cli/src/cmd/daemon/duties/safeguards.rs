use std::sync::Arc;

use co_core::Refusal;
use co_watch::safeguards::Safeguards;

use super::Starting;
use crate::cmd::daemon::{
    common::Common,
    staffed::StoreStaffed,
};

impl Starting<'_> {
    /// Starts [`Safeguards`].
    pub(crate) fn safeguards(&mut self) -> Result<(), Refusal> {
        let Common { daemon, staff, .. } = self.common;
        let staff = StoreStaffed::of(
            &daemon.home,
            Arc::clone(staff),
            daemon.settings.clone(),
            Arc::clone(daemon.store.reading()),
        );
        self.start(Safeguards { staff })
    }
}
