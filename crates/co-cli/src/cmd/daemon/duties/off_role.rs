use std::sync::Arc;

use co_core::Refusal;
use co_watch::astray::OffRole;

use super::Starting;
use crate::cmd::daemon::{
    common::Common,
    staffed::{
        RoleAssigns,
        StoreStaffed,
    },
};

impl Starting<'_> {
    /// Starts [`OffRole`].
    pub(crate) fn off_role(&mut self) -> Result<(), Refusal> {
        let Common { daemon, staff, .. } = self.common;
        let off_role = OffRole {
            staff: StoreStaffed::of(
                &daemon.home,
                Arc::clone(staff),
                daemon.settings.clone(),
                Arc::clone(daemon.store.reading()),
            ),
            assigns: RoleAssigns {
                build: daemon.build.clone(),
                staff: Arc::clone(staff),
            },
        };
        self.start(off_role)
    }
}
