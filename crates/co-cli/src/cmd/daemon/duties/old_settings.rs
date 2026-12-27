use std::sync::Arc;

use co_core::Refusal;
use co_watch::oldsettings::OldSettings;

use super::Starting;

impl Starting<'_> {
    /// Starts [`OldSettings`].
    pub(crate) fn old_settings(&mut self) -> Result<(), Refusal> {
        let stamps = Arc::clone(&self.common.daemon.stamps);
        self.start(OldSettings(stamps))
    }
}
