use std::sync::Arc;

use co_core::Refusal;
use co_watch::unseated::Unseated;

use super::Starting;
use crate::cmd::daemon::common::Common;

impl Starting<'_> {
    /// Starts [`Unseated`].
    pub(crate) fn unseated(&mut self) -> Result<(), Refusal> {
        let Common {
            daemon,
            staff,
            board,
            merge_looks,
            ..
        } = self.common;
        self.start(Unseated {
            staff: Arc::clone(staff),
            sends: self.duties.sends.clone(),
            settings: daemon.settings.clone(),
            board: board.clone(),
            lacks: Arc::new(merge_looks.clone()),
            carried: self.common.tells_carried(),
            next: None,
        })
    }
}
