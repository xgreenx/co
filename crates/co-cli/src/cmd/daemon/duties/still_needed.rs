use std::sync::Arc;

use co_core::Refusal;
use co_watch::stillneeded::StillNeeded;

use super::Starting;
use crate::cmd::daemon::{
    common::Common,
    needing::Needing,
};

impl Starting<'_> {
    /// Starts [`StillNeeded`].
    pub(crate) fn still_needed(&mut self) -> Result<(), Refusal> {
        let common = self.common;
        let Common {
            daemon,
            staff,
            screens,
            ..
        } = self.common;
        let needed = StillNeeded {
            store: daemon.store.clone(),
            sends: self.duties.sends.clone(),
            settings: daemon.settings.clone(),
            owner: Needing {
                questions: common.questioning(),
                staff: Arc::clone(staff),
                screens: Arc::clone(screens),
                build: daemon.build.clone(),
            },
        };
        self.start(needed)
    }
}
