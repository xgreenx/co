use std::{
    env,
    sync::Arc,
};

use co_core::Refusal;
use co_run::Runs;
use co_watch::callersindex::Reviewed;

use super::Starting;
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
        let own = env::current_exe()
            .map_err(|error| Refusal::new(format!("co's own program: {error}")))?;
        self.start(GuardRuns {
            github: daemon.github(),
            linter: daemon.linter.clone(),
            reviewed: Arc::clone(standings) as Arc<dyn Reviewed>,
            staff: Arc::clone(staff),
            runs: Runs::home(&daemon.home)?,
            co: own,
        })
    }
}
