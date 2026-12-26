use std::sync::Arc;

use co_core::Refusal;
use co_watch::stuck::Stuck;

use crate::cmd::daemon::common::Common;
use crate::cmd::daemon::present::Present;
use crate::cmd::daemon::staffed::StoreStaffed;

use super::Starting;

impl Starting<'_> {
    /// Starts [`Stuck`].
    pub fn stuck(&mut self) -> Result<(), Refusal> {
        let Common {
            daemon, room, staff, ..
        } = self.common;
        let stuck = Stuck {
            attendance: Present(daemon.standings(room, daemon.limits()?)),
            staff: StoreStaffed::of(&daemon.home, Arc::clone(staff), Arc::clone(daemon.store.reading())),
            room: Arc::clone(room),
            due: None,
        };
        self.start(stuck)
    }
}
