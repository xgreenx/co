use std::sync::Arc;

use co_core::Refusal;
use co_watch::leadlast::{LeadLast, Looked};

use super::Starting;
use crate::cmd::daemon::common::Common;

impl Starting<'_> {
    /// Starts [`LeadLast`].
    pub fn lead_last(&mut self) -> Result<(), Refusal> {
        let Common { daemon, staff, .. } = self.common;
        let leads = LeadLast {
            staff: Arc::clone(staff),
            sends: self.duties.sends.clone(),
            github: daemon.github(),
            carry: Arc::clone(&daemon.carry),
            routing: daemon.settings.now().config.routing.clone(),
            looked: Looked::default(),
        };
        self.start(leads)
    }
}
