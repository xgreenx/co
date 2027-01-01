use co_core::Refusal;
use co_watch::openers::Openers;

use super::Starting;
use crate::cmd::daemon::common::Common;

impl Starting<'_> {
    /// Starts [`Openers`].
    pub(crate) fn openers(&mut self) -> Result<(), Refusal> {
        let Common { daemon, .. } = self.common;
        self.start(Openers {
            store: daemon.store.clone(),
            github: daemon.github(),
            settings: daemon.settings.clone(),
            ours: Default::default(),
            hidden: Default::default(),
            strangers: Default::default(),
        })
    }
}
