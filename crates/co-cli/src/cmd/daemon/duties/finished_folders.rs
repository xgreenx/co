use std::sync::Arc;

use co_core::Refusal;
use co_watch::finishedfolders::FinishedFolders;

use super::Starting;
use crate::cmd::daemon::{
    common::Common,
    serves::Serves,
};

impl Starting<'_> {
    /// Starts [`FinishedFolders`], for the company's daemon alone: any other one beside it reads the same disk.
    pub(crate) fn finished_folders(&mut self) -> Result<(), Refusal> {
        let Common {
            daemon,
            staff,
            disk,
            ..
        } = self.common;
        if daemon.serves != Serves::Company {
            return Ok(());
        }
        let runs = self.queue()?;
        let sends = self.duties.sends.clone();
        self.start(FinishedFolders {
            ends: Arc::new(disk.clone()),
            github: daemon.github(),
            staff: Arc::clone(staff),
            store: Arc::clone(daemon.store.reading()),
            runs,
            sends,
        })
    }
}
