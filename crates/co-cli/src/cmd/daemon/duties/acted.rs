use std::sync::Arc;

use co_core::Refusal;
use co_watch::acted::Acted;

use super::Starting;

impl Starting<'_> {
    /// Starts [`Acted`].
    pub(crate) fn acted(&mut self) -> Result<(), Refusal> {
        self.start(Acted {
            sends: self.duties.sends.clone(),
            staff: Arc::clone(&self.common.staff),
        })
    }
}
