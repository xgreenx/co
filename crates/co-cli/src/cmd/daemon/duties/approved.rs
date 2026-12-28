use std::sync::Arc;

use co_core::Refusal;
use co_watch::approved::Approved;

use super::Starting;
use crate::cmd::daemon::common::Common;

impl Starting<'_> {
    /// Starts [`Approved`].
    pub(crate) fn approved(&mut self) -> Result<(), Refusal> {
        let Common {
            daemon,
            room,
            staff,
            ..
        } = self.common;
        let approved = Approved {
            staff: Arc::clone(staff),
            room: Arc::clone(room),
            settings: daemon.settings.clone(),
            github: daemon.github(),
            yes: daemon.yes(),
            known: daemon.known.clone(),
            unread: false,
        };
        self.start(approved)
    }
}
