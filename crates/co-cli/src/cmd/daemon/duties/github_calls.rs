use co_core::Refusal;
use co_watch::githubcalls::GitHubCalls;

use super::Starting;
use crate::cmd::daemon::common::Common;

impl Starting<'_> {
    /// Starts [`GitHubCalls`].
    pub(crate) fn github_calls(&mut self) -> Result<(), Refusal> {
        let Common { daemon, .. } = self.common;
        self.start(GitHubCalls {
            counts: daemon.asked.clone(),
            github: daemon.github(),
        })
    }
}
