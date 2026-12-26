use std::sync::Arc;

use co_core::Refusal;
use co_watch::unbegun::{Clocks, Unbegun};

use crate::cmd::daemon::common::Common;
use crate::cmd::daemon::present::Present;

use super::Starting;

impl Starting<'_> {
    /// Starts [`Unbegun`].
    pub fn unbegun(&mut self) -> Result<(), Refusal> {
        let Common {
            daemon,
            room,
            staff,
            begun,
            ..
        } = self.common;
        let unbegun = Unbegun {
            sends: self.duties.sends.clone(),
            begun: begun.clone(),
            staff: Arc::clone(staff),
            attendance: Present(daemon.standings(room, daemon.limits()?)),
            clocks: Clocks::default(),
        };
        self.start(unbegun)
    }
}
