use std::sync::Arc;

use co_core::Refusal;
use co_watch::quiet::SlowBuilds;

use crate::cmd::daemon::common::Common;

use super::Starting;

impl Starting<'_> {
    /// Starts [`SlowBuilds`], where the settings name the file that keeps builds quiet.
    pub fn slow_builds(&mut self) -> Result<(), Refusal> {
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
