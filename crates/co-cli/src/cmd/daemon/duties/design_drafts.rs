use std::sync::Arc;

use co_core::Refusal;
use co_watch::designdrafts::DesignDrafts;

use super::Starting;

impl Starting<'_> {
    /// Starts [`DesignDrafts`].
    pub(crate) fn design_drafts(&mut self) -> Result<(), Refusal> {
        let drafts = Arc::clone(&self.common.drafts);
        self.start(DesignDrafts { drafts, next: None })
    }
}
