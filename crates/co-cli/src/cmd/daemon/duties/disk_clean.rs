use std::sync::Arc;

use co_core::Refusal;
use co_watch::{
    diskclean::DiskClean,
    diskspace::DiskOf,
};

use super::Starting;
use crate::cmd::daemon::serves::Serves;

impl Starting<'_> {
    /// Starts [`DiskClean`], for the company's daemon alone: any other one beside it reads the same disk.
    pub(crate) fn disk_clean(&mut self) -> Result<(), Refusal> {
        let daemon = self.common.daemon;
        if daemon.serves != Serves::Company {
            return Ok(());
        }
        self.start(DiskClean {
            disk: DiskOf(daemon.home.work()),
            frees: Arc::new(self.common.disk.clone()),
            build: daemon.build.clone(),
        })
    }
}
