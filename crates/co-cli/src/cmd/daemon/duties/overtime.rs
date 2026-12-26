use std::sync::Arc;

use co_core::{
    Build,
    Refusal,
};
use co_watch::overtime::Overtime;

use super::Starting;
use crate::cmd::daemon::{
    BUILD,
    common::Common,
};

impl Starting<'_> {
    /// Starts [`Overtime`].
    pub(crate) fn overtime(&mut self) -> Result<(), Refusal> {
        let Common { daemon, room, .. } = self.common;
        let build = Build::at(daemon.main.join(BUILD));
        let overtime = Overtime {
            store: Arc::clone(daemon.store.reading()),
            room: Arc::clone(room),
            runs: self.queue()?,
            build,
            sends: self.duties.sends.clone(),
        };
        self.start(overtime)
    }
}
