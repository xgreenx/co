use std::sync::Arc;

use co_core::Refusal;
use co_watch::standings::reads::RequestReads;

use super::Starting;

impl Starting<'_> {
    /// Starts [`RequestReads`].
    pub(crate) fn request_reads(&mut self) -> Result<(), Refusal> {
        let requests = Arc::clone(&self.common.standings);
        self.start(RequestReads {
            requests,
            tried: Vec::new(),
        })
    }
}
