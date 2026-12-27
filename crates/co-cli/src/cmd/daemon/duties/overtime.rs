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
        let Common {
            daemon,
            room,
            crowd,
            row_runs,
            ..
        } = self.common;
        let build = Build::at(daemon.main.join(BUILD));
        let overtime = Overtime {
            store: Arc::clone(daemon.store.reading()),
            room: Arc::clone(room),
            runs: Arc::clone(row_runs),
            line: Arc::clone(&crowd.line),
            build,
            sends: self.duties.sends.clone(),
        };
        self.start(overtime)
    }
}
