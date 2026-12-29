use std::sync::Arc;

use co_core::Refusal;

use super::Starting;
use crate::cmd::daemon::{
    common::Common,
    draftreviews::DraftReviews,
};

impl Starting<'_> {
    /// Starts [`DraftReviews`].
    pub(crate) fn draft_reviews(&mut self) -> Result<(), Refusal> {
        let Common {
            daemon,
            staff,
            board,
            ..
        } = self.common;
        self.start(DraftReviews {
            staff: Arc::clone(staff),
            drafts: Arc::new(board.clone()),
            work: daemon.home.work(),
            state: daemon.home.state_dir(&daemon.id),
        })
    }
}
