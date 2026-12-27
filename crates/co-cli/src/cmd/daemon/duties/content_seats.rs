use std::sync::Arc;

use co_core::Refusal;

use super::Starting;
use crate::cmd::daemon::{
    common::Common,
    contentseats::ContentSeats,
};

impl Starting<'_> {
    /// Starts [`ContentSeats`].
    pub(crate) fn content_seats(&mut self) -> Result<(), Refusal> {
        let Common {
            daemon,
            room,
            staff,
            standings,
            ..
        } = self.common;
        let looks = daemon.looks(room, &daemon.github(), Arc::clone(staff) as _);
        self.start(ContentSeats::of(looks, Arc::clone(standings) as _))
    }
}
