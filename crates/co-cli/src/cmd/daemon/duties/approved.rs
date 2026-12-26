use std::sync::Arc;

use co_core::Refusal;
use co_watch::approved::Approved;

use super::Starting;
use crate::cmd::daemon::common::Common;

impl Starting<'_> {
    /// Starts [`Approved`].
    pub fn approved(&mut self) -> Result<(), Refusal> {
        let Common {
            daemon, room, staff, ..
        } = self.common;
        let approved = Approved {
            staff: Arc::clone(staff),
            room: Arc::clone(room),
            config: daemon.settings.now().config.clone(),
            github: daemon.github(),
            known: daemon.known.clone(),
        };
        self.start(approved)
    }
}
