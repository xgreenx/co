//! The pause after GitHub refuses a call for a rate limit. GitHub counts GraphQL and REST calls apart, so each has a
//! pause of its own.

use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use crate::github::Result;
use crate::github::error::GitHubError;

/// How long nothing is asked after a refusal: GitHub asks for a minute at least, and `gh` prints no time to come back
/// at.
const PAUSE: Duration = Duration::from_secs(60);
/// What GitHub says of each of its limits, in a refusal's text.
const REFUSED: &str = "rate limit";

/// What GitHub counts a call against.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Quota {
    /// GraphQL, which most of `gh`'s own commands ask too.
    GraphQl,
    /// The REST API.
    Rest,
    /// The search, by the minute.
    Search,
}

impl Quota {
    /// The quota `gh <args>` takes from.
    pub(crate) fn of(args: &[&str]) -> Quota {
        match args {
            ["search", ..] => Quota::Search,
            ["api", route, ..] if *route != "graphql" => Quota::Rest,
            _ => Quota::GraphQl,
        }
    }
}

/// Until when nothing is asked of each quota GitHub refused a call for.
pub(crate) struct Pauses {
    until: Mutex<HashMap<Quota, Instant>>,
    length: Duration,
}

impl Default for Pauses {
    fn default() -> Pauses {
        Pauses::of(PAUSE)
    }
}

impl Pauses {
    /// Pauses of `length` each.
    pub(crate) fn of(length: Duration) -> Pauses {
        Pauses {
            until: Mutex::default(),
            length,
        }
    }

    /// What `ask` answers, a call that takes from `quota`; not asked while that is paused. A refusal for a rate limit
    /// starts the pause.
    pub(crate) fn ask<T>(&self, quota: Quota, ask: impl FnOnce() -> Result<T>) -> Result<T> {
        let now = Instant::now();
        let paused = self
            .until
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&quota)
            .copied();
        if let Some(left) = paused
            .and_then(|until| until.checked_duration_since(now))
            .filter(|left| !left.is_zero())
        {
            return Err(GitHubError::Paused { left });
        }
        let answer = ask();
        if let Err(GitHubError::Failed { stderr, .. }) = &answer
            && stderr.contains(REFUSED)
        {
            let mut until = self.until.lock().unwrap_or_else(PoisonError::into_inner);
            until.insert(quota, Instant::now() + self.length);
        }
        answer
    }
}
