use std::sync::Arc;

use co_core::{
    Refusal,
    SystemClock,
};
use co_watch::pieceasks::PieceAsks;

use super::Starting;
use crate::cmd::daemon::common::Common;

impl Starting<'_> {
    /// Starts [`PieceAsks`].
    pub(crate) fn piece_asks(&mut self) -> Result<(), Refusal> {
        let Common {
            daemon,
            room,
            staff,
            next,
            ..
        } = self.common;
        self.start(PieceAsks {
            sends: daemon.sends(room, staff, Arc::new(SystemClock)),
            staff: Arc::clone(staff) as _,
            tasks: Arc::clone(staff) as _,
            attendance: self.present()?,
            offers: next.clone(),
            next: None,
        })
    }
}
