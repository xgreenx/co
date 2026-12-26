use std::sync::Arc;

use co_core::Refusal;
use co_watch::calls::{self, Calls};
use co_watch::duty::Records;
use co_watch::recalls::Pushes;

use crate::cmd::daemon::common::Common;
use crate::cmd::daemon::present::Present;

use super::Starting;

impl Starting<'_> {
    /// Starts [`Calls`], where the settings have reviewers called.
    pub fn calls(&mut self) -> Result<(), Refusal> {
        let Common {
            daemon,
            room,
            staff,
            calls,
            board,
            ..
        } = self.common;
        if daemon.config.routing.reviewers_called.is_some() {
            let calls = Calls {
                staff: Arc::clone(staff),
                store: Arc::clone(daemon.store.reading()),
                sends: self.duties.sends.clone(),
                github: daemon.github(),
                carry: Arc::clone(&daemon.carry),
                config: daemon.config.clone(),
                attendance: Present(daemon.standings(room, daemon.limits()?)),
                news: calls.clone(),
                board: board.clone(),
                pushes: Pushes(Records::of(&daemon.home, &daemon.id).folder.join(Pushes::FILE)),
                looked: calls::Looked::default(),
            };
            self.start(calls)?;
        }
        Ok(())
    }
}
