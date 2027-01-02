use std::sync::Arc;

use co_core::Refusal;

use super::Starting;
use crate::cmd::daemon::idlelints::IdleLints;

impl Starting<'_> {
    /// Starts [`IdleLints`].
    pub(crate) fn idle_lints(&mut self) -> Result<(), Refusal> {
        let store = Arc::clone(self.common.daemon.store.reading());
        let build = self.common.daemon.build.clone();
        self.start(IdleLints { store, build })
    }
}
