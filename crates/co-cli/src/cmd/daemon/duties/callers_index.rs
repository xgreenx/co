use std::sync::Arc;

use co_core::Refusal;
use co_core::company::PROGRAM_REPOSITORY;
use co_watch::callersindex::{CallersIndex, Reviewed};

use super::Starting;
use crate::cmd::daemon::common::Common;

/// The folder of the copies that tell what a request changes, in the daemon's state.
const TRACED: &str = "traced-mirrors";

impl Starting<'_> {
    /// Starts [`CallersIndex`].
    pub fn callers_index(&mut self) -> Result<(), Refusal> {
        let Common {
            daemon,
            standings,
            indexes_heard,
            ..
        } = self.common;
        let repo = PROGRAM_REPOSITORY.parse()?;
        self.start(CallersIndex {
            github: daemon.github(),
            state: daemon.home.state_dir(&daemon.id),
            mirrors: daemon.mirrors(TRACED),
            repo,
            reviewed: Arc::clone(standings) as Arc<dyn Reviewed>,
            heard: indexes_heard.clone(),
        })
    }
}
