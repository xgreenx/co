use std::sync::Arc;

use co_core::Refusal;
use co_watch::gripes::TopGripes;

use super::Starting;
use crate::cmd::daemon::common::Common;

impl Starting<'_> {
    /// Starts [`TopGripes`].
    pub(crate) fn gripes(&mut self) -> Result<(), Refusal> {
        let Common { daemon, .. } = self.common;
        let gripes = TopGripes {
            store: Arc::clone(daemon.store.reading()),
            build: daemon.build.clone(),
        };
        self.start(gripes)
    }
}
