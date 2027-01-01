use std::sync::Arc;

use co_core::Refusal;
use co_watch::stuck::Stuck;

use super::Starting;
use crate::cmd::daemon::{
    common::Common,
    staffed::StoreStaffed,
};

impl Starting<'_> {
    /// Starts [`Stuck`].
    pub(crate) fn stuck(&mut self) -> Result<(), Refusal> {
        let Common {
            daemon,
            room,
            staff,
            ..
        } = self.common;
        let stuck = Stuck {
            attendance: self.present()?,
            staff: StoreStaffed::of(
                &daemon.home,
                Arc::clone(staff),
                daemon.settings.clone(),
                Arc::clone(daemon.store.reading()),
            ),
            room: Arc::clone(room),
            due: None,
        };
        self.start(stuck)
    }
}
