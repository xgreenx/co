use std::sync::Arc;

use co_core::Refusal;
use co_watch::deploys::Deploys;

use crate::cmd::daemon::common::Common;
use crate::cmd::daemon::staffed::StoreStaffed;

use super::Starting;

impl Starting<'_> {
    /// Starts [`Deploys`], where the settings name a workflow that deploys.
    pub fn deploys(&mut self) -> Result<(), Refusal> {
        let Common {
            daemon,
            staff,
            underway,
            runs_heard,
            ..
        } = self.common;
        if !daemon.parts.deploys.is_empty() {
            let deploys = Deploys {
                rows: daemon.parts.deploys.clone(),
                github: daemon.github(),
                staffed: StoreStaffed::of(&daemon.home, Arc::clone(staff), Arc::clone(daemon.store.reading())),
                staff: Arc::clone(staff),
                store: daemon.store.clone(),
                routing: daemon.config.routing.clone(),
                heard: runs_heard.clone(),
                underway: underway.clone(),
                tried: Vec::new(),
            };
            self.start(deploys)?;
        }
        Ok(())
    }
}
