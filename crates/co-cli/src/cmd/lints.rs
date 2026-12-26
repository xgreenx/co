//! What the daemon's lint says of a member's pull request.

use std::time::Duration;

use co_core::Refusal;
use co_core::daemon::ask;
use co_github::github::pull_request::PullRequest;
use co_watch::lints::{LintAsk, LintRoute, Linted};

use crate::Company;

/// How long the daemon may take: it may have to fetch the repository first.
const JUDGED: Duration = Duration::from_secs(60);

impl Company<'_> {
    /// What the lint says of `pr`; none where it says nothing, or doesn't read it.
    pub(crate) fn linted(&self, pr: &PullRequest) -> Result<Option<Linted>, Refusal> {
        match LintAsk::of(pr) {
            Some(change) => Ok(ask::<LintRoute>(self.daemon()?, &change, JUDGED)?),
            None => Ok(None),
        }
    }
}
