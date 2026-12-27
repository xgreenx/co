use co_core::{
    Build,
    Refusal,
};
use co_shown::PageFile;
use co_watch::unnamed::LostEntries;

use super::Starting;
use crate::cmd::daemon::{
    BUILD,
    common::Common,
};

impl Starting<'_> {
    /// Starts [`LostEntries`].
    pub(crate) fn lost_entries(&mut self) -> Result<(), Refusal> {
        let Common {
            daemon, screens, ..
        } = self.common;
        let list = PageFile::path(&Build::at(daemon.main.join(BUILD)));
        self.start(LostEntries {
            screens: screens.clone(),
            list,
        })
    }
}
