use std::sync::Arc;

use co_core::Refusal;
use co_watch::quiet::SlowBuilds;

use super::Starting;
use crate::cmd::daemon::common::Common;

impl Starting<'_> {
    /// Starts [`SlowBuilds`], where the settings name the file that keeps builds quiet.
    pub(crate) fn slow_builds(&mut self) -> Result<(), Refusal> {
        let Common { daemon, .. } = self.common;
        if let Some(file) = daemon.quiet_file() {
            let store = daemon.store.clone();
            self.start(SlowBuilds {
                store: Arc::clone(store.reading()),
                file,
            })?;
        }
        Ok(())
    }
}
