use co_core::Refusal;
use co_watch::diskspace::{
    DiskOf,
    DiskSpace,
    Room,
};

use super::Starting;
use crate::cmd::daemon::common::Common;

impl Starting<'_> {
    /// Starts [`DiskSpace`].
    pub(crate) fn disk_space(&mut self) -> Result<(), Refusal> {
        let Common { daemon, .. } = self.common;
        let work = daemon.home.work();
        let disk = DiskOf(work.clone());
        let room = Room::in_build(&daemon.build)?;
        self.start(DiskSpace { disk, work, room })
    }
}
