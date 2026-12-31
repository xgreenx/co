use std::sync::Arc;

use co_core::Refusal;
use co_watch::coworkers::{
    Coworkers,
    Looked,
};

use super::Starting;
use crate::cmd::daemon::common::Common;

impl Starting<'_> {
    /// Starts [`Coworkers`], for the company's daemon alone.
    pub(crate) fn coworkers(&mut self) -> Result<(), Refusal> {
        let Common {
            daemon,
            staff,
            coworkers,
            room,
            ..
        } = self.common;
        let Some(replying) = daemon.replying() else {
            return Ok(());
        };
        self.start(Coworkers {
            staff: Arc::clone(staff),
            sends: self.duties.sends.clone(),
            github: daemon.github(),
            replying: Arc::new(replying),
            build: daemon.build.clone(),
            carry: Arc::clone(&daemon.carry),
            turns: self.common.tells_carried(),
            records: daemon.records(room),
            news: coworkers.clone(),
            looked: Looked::default(),
        })
    }
}
