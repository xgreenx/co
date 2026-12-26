use co_core::Refusal;
use co_watch::diskspace::{DiskOf, DiskSpace};

use crate::cmd::daemon::common::Common;

use super::Starting;

impl Starting<'_> {
    /// Starts [`DiskSpace`].
    pub fn disk_space(&mut self) -> Result<(), Refusal> {
        let Common { daemon, .. } = self.common;
        let work = daemon.home.work();
        let disk = DiskOf(work.clone());
        self.start(DiskSpace { disk, work })
    }
}
