use co_core::Refusal;
use co_watch::diskspace::{
    DiskOf,
    DiskSpace,
};

use super::Starting;
use crate::cmd::daemon::common::Common;

impl Starting<'_> {
    /// Starts [`DiskSpace`].
    pub(crate) fn disk_space(&mut self) -> Result<(), Refusal> {
        let Common { daemon, .. } = self.common;
        let work = daemon.home.work();
        self.start_live(&daemon.parts.room, move |room| {
            Some(DiskSpace {
                disk: DiskOf(work.clone()),
                work: work.clone(),
                room: *room,
            })
        })
    }
}
