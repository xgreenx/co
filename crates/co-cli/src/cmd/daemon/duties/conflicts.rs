use std::sync::Arc;

use co_core::Refusal;
use co_watch::{
    conflicts::Conflicts,
    onduty::OnDuty,
};

use super::Starting;
use crate::cmd::daemon::{
    common::Common,
    copies::CopyUse,
};

impl Starting<'_> {
    /// Starts [`Conflicts`].
    pub(crate) fn conflicts(&mut self) -> Result<(), Refusal> {
        let Common {
            daemon,
            room,
            staff,
            conflicts_heard,
            ..
        } = self.common;
        let mirrors = daemon.mirrors(CopyUse::Conflicts);
        let conflicts = Conflicts::of(
            daemon.github(),
            OnDuty {
                staff: Arc::clone(staff),
                settings: daemon.settings.clone(),
            },
            mirrors,
            conflicts_heard.clone(),
            Arc::clone(room),
        );
        self.start(conflicts)
    }
}
