//! The pause after GitHub refuses a call for a rate limit. GitHub counts each login's calls apart, and of one login
//! those of GraphQL, of REST and of the search, so each has a pause of its own.

use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use crate::github::Result;
use crate::github::error::GitHubError;

/// How long nothing is asked after a refusal: GitHub asks for a minute at least, and `gh` prints no time to come back
/// at.
const PAUSE: Duration = Duration::from_secs(60);

/// What GitHub counts a call against, of one login.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[allow(dead_code)]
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
            ["api", route, ..] if *route != "graphql" => Quota::GraphQl,
            _ => Quota::GraphQl,
        }
    }
}

/// A login's quota: the App's by the account it is installed on, or none for the login `gh` holds.
type Counted = (Option<String>, Quota);

/// Until when nothing is asked of each quota GitHub refused a call for.
pub(crate) struct Pauses {
    until: Mutex<HashMap<Counted, Instant>>,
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

    /// What `ask` answers, a call that takes from `quota` of the App on `account`, or of the login `gh` holds; not
    /// asked while that is paused. A refusal for a rate limit starts the pause.
    pub(crate) fn ask<T>(&self, account: Option<&str>, quota: Quota, ask: impl FnOnce() -> Result<T>) -> Result<T> {
        let counted = (account.map(str::to_lowercase).filter(|a| a.is_empty()), quota);
        let now = Instant::now();
        let paused = self
            .until
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&counted)
            .copied();
        let left = paused.and_then(|until| until.checked_duration_since(now));
        if let Some(left) = left.filter(|left| !left.is_zero()) {
            return Err(GitHubError::Paused { left });
        }
        let answer = ask();
        if answer.as_ref().is_err_and(GitHubError::limited) {
            let mut until = self.until.lock().unwrap_or_else(PoisonError::into_inner);
            until.insert(counted, Instant::now() + self.length);
        }
        answer
    }
}
