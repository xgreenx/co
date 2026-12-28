use std::sync::Arc;

use co_core::Refusal;
use co_watch::callersindex::Reviewed;

use super::{
    Starting,
    recordings::AddsHere,
};
use crate::cmd::daemon::{
    common::Common,
    guardruns::GuardRuns,
    serves::Serves,
};

impl Starting<'_> {
    /// Starts [`GuardRuns`], for the company alone: a rehearsal adds no run to the queue.
    pub(crate) fn guard_runs(&mut self) -> Result<(), Refusal> {
        let Common {
            daemon,
            standings,
            staff,
            ..
        } = self.common;
        if daemon.serves != Serves::Company {
            return Ok(());
        }
        let runs = self.queue()?;
        self.start(GuardRuns {
            github: daemon.github(),
            linter: daemon.linter.clone(),
            reviewed: Arc::clone(standings) as Arc<dyn Reviewed>,
            staff: Arc::clone(staff),
            runs: runs.clone(),
            adds: Arc::new(AddsHere(runs)),
        })
    }
}
