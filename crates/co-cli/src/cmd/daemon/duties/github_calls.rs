use co_core::Refusal;
use co_watch::githubcalls::{
    CallLog,
    GitHubCalls,
};

use super::Starting;
use crate::cmd::daemon::common::Common;

impl Starting<'_> {
    /// Starts [`GitHubCalls`].
    pub(crate) fn github_calls(&mut self) -> Result<(), Refusal> {
        let Common { daemon, .. } = self.common;
        let log = CallLog::of(&self.duties.records);
        self.start(GitHubCalls::new(daemon.asked.clone(), daemon.github(), log))
    }
}
