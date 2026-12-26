use std::sync::Arc;

use co_callers::Shelf;
use co_core::Refusal;
use co_core::company::PROGRAM_REPOSITORY;
use co_watch::callersindex::{CallersIndex, Reviewed};

use super::Starting;
use crate::cmd::daemon::common::Common;

impl Starting<'_> {
    /// Starts [`CallersIndex`].
    pub(crate) fn callers_index(&mut self) -> Result<(), Refusal> {
        let Common {
            daemon,
            standings,
            indexes_heard,
            ..
        } = self.common;
        let repo = PROGRAM_REPOSITORY.parse()?;
        self.start(CallersIndex {
            github: daemon.github(),
            shelf: Shelf::of(&daemon.home.state_dir(&daemon.id), &repo),
            repo,
            reviewed: Arc::clone(standings) as Arc<dyn Reviewed>,
            heard: indexes_heard.clone(),
        })
    }
}
