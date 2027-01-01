use std::sync::Arc;

use co_core::Refusal;
use co_watch::toolless::{
    Read,
    Toolless,
};

use super::Starting;
use crate::cmd::daemon::{
    common::Common,
    staffed::{
        StoreStaffed,
        WakeGiven,
    },
};

impl Starting<'_> {
    /// Starts [`Toolless`].
    pub(crate) fn toolless(&mut self) -> Result<(), Refusal> {
        let Common { daemon, staff, .. } = self.common;
        let toolless = Toolless {
            staff: StoreStaffed::of(
                &daemon.home,
                Arc::clone(staff),
                daemon.settings.clone(),
                Arc::clone(daemon.store.reading()),
            ),
            given: WakeGiven(daemon.build.clone()),
            read: Read::default(),
        };
        self.start(toolless)
    }
}
