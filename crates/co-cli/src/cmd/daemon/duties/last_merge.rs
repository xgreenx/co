use std::sync::Arc;

use co_core::Refusal;
use co_watch::lastmerge::LastMerge;

use crate::cmd::daemon::common::Common;
use crate::provenance::Provenance;

use super::Starting;

impl Starting<'_> {
    /// Starts [`LastMerge`].
    pub fn last_merge(&mut self) -> Result<(), Refusal> {
        let Common { daemon, staff, .. } = self.common;
        let last = LastMerge::new(
            Arc::clone(staff),
            Arc::clone(daemon.store.reading()),
            self.duties.sends.clone(),
            daemon.github(),
            Provenance::here().commit().map(str::to_owned),
        );
        self.start(last)
    }
}
