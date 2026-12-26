//! The pause after GitHub refuses a call for a rate limit. GitHub counts each login's calls apart, and of one login
//! those of GraphQL, of REST and of the search, so each has a pause of its own.

use std::{
    collections::HashMap,
    sync::Mutex,
    time::Duration,
};

use co_core::Whole as _;
use jiff::{
    SignedDuration,
    Timestamp,
};
use serde::{
    Deserialize,
    Serialize,
};

use crate::github::{
    Result,
    error::GitHubError,
};

/// How long nothing is asked after a refusal that names no time to come back at: GitHub asks for a minute at least.
const PAUSE: Duration = Duration::from_secs(60);
/// The longest pause, whatever time a refusal names: every limit begins anew within an hour.
const LONGEST: SignedDuration = SignedDuration::from_hours(1);

/// What GitHub counts a call against, of one login.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize,
)]
#[serde(rename_all = "lowercase")]
pub enum Quota {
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

/// A login's quota: the App's by the account it is installed on, or none for the login `gh` holds.
type Counted = (Option<String>, Quota);

/// Until when nothing is asked of each quota GitHub refused a call for, by the clock on the wall.
pub(crate) struct Pauses {
    until: Mutex<HashMap<Counted, Timestamp>>,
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
    pub(crate) fn ask<T>(
        &self,
        account: Option<&str>,
        quota: Quota,
        ask: impl FnOnce() -> Result<T>,
    ) -> Result<T> {
        let counted = (account.map(str::to_lowercase), quota);
        let now = Timestamp::now();
        let paused = self.until.lock().whole().get(&counted).copied();
        let left =
            paused.and_then(|until| Duration::try_from(until.duration_since(now)).ok());
        if let Some(left) = left.filter(|left| !left.is_zero()) {
            return Err(GitHubError::Paused { left });
        }
        let answer = ask();
        if let Some(error) = answer.as_ref().err().filter(|error| error.limited()) {
            let now = Timestamp::now();
            let until = error.until().map(|until| until.min(now + LONGEST));
            let mut paused = self.until.lock().whole();
            paused.insert(counted, until.unwrap_or(now + self.length));
        }
        answer
    }
}
