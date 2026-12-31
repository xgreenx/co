use std::sync::Arc;

use co_core::{
    Refusal,
    System,
};
use co_watch::rounds::{
    Looked,
    RoundTells,
};

use super::Starting;
use crate::cmd::daemon::common::Common;

impl Starting<'_> {
    /// Starts [`RoundTells`].
    pub(crate) fn rounds(&mut self) -> Result<(), Refusal> {
        let Common {
            daemon,
            room,
            staff,
            ..
        } = self.common;
        let rounds = RoundTells {
            hands: daemon.looks(room, &daemon.github(), Arc::clone(staff) as _),
            staff: Arc::clone(staff),
            room: Arc::clone(&self.duties.sends.room),
            carry: Arc::clone(&daemon.carry),
            settings: daemon.settings.clone(),
            turns: self.common.tells_carried(),
            work: daemon.home.work(),
            home: daemon.home.clone(),
            runner: Arc::new(System::default()),
            looked: Looked::default(),
        };
        self.start(rounds)
    }
}
