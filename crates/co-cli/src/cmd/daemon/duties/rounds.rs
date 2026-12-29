use std::sync::Arc;

use co_core::Refusal;
use co_watch::rounds::{
    Looked,
    RoundTells,
};

use super::Starting;
use crate::cmd::daemon::common::Common;

impl Starting<'_> {
    /// Starts [`RoundTells`].
    pub(crate) fn rounds(&mut self) -> Result<(), Refusal> {
        let Common { daemon, staff, .. } = self.common;
        let rounds = RoundTells {
            staff: Arc::clone(staff),
            room: Arc::clone(&self.duties.sends.room),
            carry: Arc::clone(&daemon.carry),
            settings: daemon.settings.clone(),
            looked: Looked::default(),
        };
        self.start(rounds)
    }
}
