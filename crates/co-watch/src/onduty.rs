//! The staff with who of it is off, which a duty reads together.

use std::sync::Arc;

use co_core::{
    Refusal,
    StaffLimits,
};
use co_messages::members::KeptStaff;
use co_store::{
    index::Index,
    roster::Roster,
    settings::Settings,
};

/// The staff, and the settings that say who is off.
pub struct OnDuty {
    /// The tasks and the roster.
    pub staff: Arc<KeptStaff>,
    /// The settings, which say who is off.
    pub settings: Settings,
}

impl OnDuty {
    /// What `read` takes from the tasks, the roster and who is off, as they stand now.
    pub fn read<T>(
        &self,
        read: impl FnOnce(&Index, &Roster, &StaffLimits) -> T,
    ) -> Result<T, Refusal> {
        let set = self.settings.now();
        self.staff
            .read(|index, roster| read(index, roster, &set.limits))
    }
}
