use std::sync::Arc;

use co_core::{Build, Refusal};
use co_watch::crowded::Crowded;

use super::Starting;
use crate::cmd::daemon::BUILD;
use crate::cmd::daemon::common::Common;

impl Starting<'_> {
    /// Starts [`Crowded`].
    pub(crate) fn crowded(&mut self) -> Result<(), Refusal> {
        let Common { daemon, staff, .. } = self.common;
        self.start(Crowded {
            build: Build::at(daemon.main.join(BUILD)),
            staff: Arc::clone(staff),
            github: daemon.github(),
        })
    }
}
