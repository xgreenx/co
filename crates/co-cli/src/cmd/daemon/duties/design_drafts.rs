use std::sync::Arc;

use co_core::Refusal;
use co_watch::designdrafts::DesignDrafts;

use super::Starting;

impl Starting<'_> {
    /// Starts [`DesignDrafts`].
    pub(crate) fn design_drafts(&mut self) -> Result<(), Refusal> {
        let drafts = Arc::clone(&self.common.drafts);
        let room = Arc::clone(&self.common.room);
        self.start(DesignDrafts {
            drafts,
            room,
            next: None,
        })
    }
}
