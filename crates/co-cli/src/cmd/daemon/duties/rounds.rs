use std::sync::Arc;

use co_core::Refusal;
use co_watch::rounds::{
    Looked,
    Rounds,
};

use super::Starting;
use crate::cmd::daemon::common::Common;

impl Starting<'_> {
    /// Starts [`Rounds`].
    pub(crate) fn rounds(&mut self) -> Result<(), Refusal> {
        let Common { daemon, staff, .. } = self.common;
        let rounds = Rounds {
            staff: Arc::clone(staff),
            room: Arc::clone(&self.duties.sends.room),
            carry: Arc::clone(&daemon.carry),
            settings: daemon.settings.clone(),
            looked: Looked::default(),
        };
        self.start(rounds)
    }
}
