use std::sync::Arc;

use co_core::Refusal;
use co_watch::{
    calls::{
        self,
        Calls,
    },
    duty::Records,
    recalls::Pushes,
};

use super::Starting;
use crate::cmd::daemon::common::Common;

impl Starting<'_> {
    /// Starts [`Calls`], where the settings have reviewers called.
    pub(crate) fn calls(&mut self) -> Result<(), Refusal> {
        let Common {
            daemon,
            staff,
            calls,
            board,
            ..
        } = self.common;
        let calls = Calls {
            staff: Arc::clone(staff),
            store: Arc::clone(daemon.store.reading()),
            sends: self.duties.sends.clone(),
            github: daemon.github(),
            carry: Arc::clone(&daemon.carry),
            settings: daemon.settings.clone(),
            attendance: self.present()?,
            news: calls.clone(),
            board: board.clone(),
            pushes: Pushes(
                Records::of(&daemon.home, &daemon.id)
                    .folder
                    .join(Pushes::FILE),
            ),
            looked: calls::Looked::default(),
        };
        self.start(calls)?;
        Ok(())
    }
}
