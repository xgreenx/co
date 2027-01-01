use std::sync::Arc;

use co_core::Refusal;
use co_watch::offers::Offers;

use super::Starting;
use crate::cmd::daemon::common::Common;

impl Starting<'_> {
    /// Starts [`Offers`].
    pub(crate) fn offers(&mut self) -> Result<(), Refusal> {
        let common = self.common;
        let Common {
            daemon,
            room,
            staff,
            offers,
            turns,
            ..
        } = self.common;
        let judge = daemon.looks(room, &daemon.github(), Arc::clone(staff) as _);
        let offers = Offers::of(
            Arc::clone(staff),
            common.sending(),
            daemon.github(),
            judge,
            (offers.clone(), Arc::clone(turns)),
        );
        self.start(offers)
    }
}
