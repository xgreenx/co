use std::sync::Arc;

use co_core::Refusal;
use co_watch::waitends::WaitEnds;

use super::Starting;
use crate::cmd::daemon::common::Common;

impl Starting<'_> {
    /// Starts [`WaitEnds`].
    pub(crate) fn wait_ends(&mut self) -> Result<(), Refusal> {
        let Common {
            daemon,
            room,
            staff,
            ..
        } = self.common;
        self.start(WaitEnds {
            staying: daemon.offers(room, staff),
            room: Arc::clone(room),
            next: None,
        })
    }
}
