use std::sync::Arc;

use co_core::Refusal;
use co_watch::leadlast::{
    LeadLast,
    Looked,
};

use super::Starting;
use crate::cmd::daemon::common::Common;

impl Starting<'_> {
    /// Starts [`LeadLast`].
    pub(crate) fn lead_last(&mut self) -> Result<(), Refusal> {
        let Common { daemon, staff, .. } = self.common;
        let leads = LeadLast {
            staff: Arc::clone(staff),
            sends: self.duties.sends.clone(),
            github: daemon.github(),
            carry: Arc::clone(&daemon.carry),
            settings: daemon.settings.clone(),
            turns: self.common.tells_carried(),
            looked: Looked::default(),
        };
        self.start(leads)
    }
}
