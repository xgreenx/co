//! What GitHub says of a login's limits in the head of each answer.

use std::collections::HashMap;
use std::str::FromStr;
use std::sync::Mutex;

use co_core::Whole as _;
use jiff::{SignedDuration, Timestamp};

use crate::github::counts::{Limit, Limits};
use crate::github::error::GitHubError;
use crate::github::pause::Quota;

/// An answer's words on the limit it took from.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Rate {
    /// The limit, where the head names all of it.
    pub(crate) limit: Option<(Quota, Limit)>,
    /// When GitHub asks to be asked again, where it says so.
    until: Option<Timestamp>,
}

impl Rate {
    /// Those of a head whose headers `header` gives by name.
    pub(crate) fn of<'a>(header: impl Fn(&'static str) -> Option<&'a str>) -> Rate {
        fn number<T: FromStr>(text: Option<&str>) -> Option<T> {
            text?.parse().ok()
        }
        let reset: Option<i64> = number(header("x-ratelimit-reset"));
        let limit = || {
            let quota = match header("x-ratelimit-resource")? {
                "core" => Quota::Rest,
                "graphql" => Quota::GraphQl,
                "search" => Quota::Search,
                _ => return None,
            };
            let limit = Limit {
                limit: number(header("x-ratelimit-limit"))?,
                used: number(header("x-ratelimit-used"))?,
                reset: reset?,
            };
            Some((quota, limit))
        };
        let after = number(header("retry-after")).and_then(|seconds: u32| {
            Timestamp::now()
                .checked_add(SignedDuration::from_secs(seconds.into()))
                .ok()
        });
        let spent = number::<u64>(header("x-ratelimit-remaining")) == Some(0);
        let begins = reset
            .filter(|_| spent)
            .and_then(|reset| Timestamp::from_second(reset).ok());
        Rate {
            limit: limit(),
            until: after.or(begins),
        }
    }

    /// The refusal of `what` with `status` in GitHub's words `message`: one for a limit where it names a limit, or a time
    /// to come back at.
    pub(crate) fn refuses(&self, what: String, status: u16, message: String) -> GitHubError {
        let waits = self.until.is_some() || message.contains("rate limit");
        if status == 429 || (status == 403 && waits) {
            return self.limits(what, status, message);
        }
        GitHubError::Refused { what, status, message }
    }

    /// The refusal of `what` for a limit that is used up.
    pub(crate) fn limits(&self, what: String, status: u16, message: String) -> GitHubError {
        GitHubError::Limited {
            what,
            status,
            message,
            until: self.until,
        }
    }
}

/// What GitHub said last of the App's limits, by the account it is installed on.
#[derive(Default)]
pub(crate) struct Rates(Mutex<HashMap<(String, Quota), Limit>>);

impl Rates {
    pub(crate) fn note(&self, account: &str, rate: Rate) {
        if let Some((quota, limit)) = rate.limit {
            self.0.lock().whole().insert((account.to_lowercase(), quota), limit);
        }
    }

    /// The limits on `account`, where answers told both of them since this was last asked.
    pub(crate) fn take(&self, account: &str) -> Option<Limits> {
        let mut told = self.0.lock().whole();
        let mut of = |quota| told.remove(&(account.to_lowercase(), quota));
        let (rest, graphql) = (of(Quota::Rest), of(Quota::GraphQl));
        Some(Limits {
            rest: rest?,
            graphql: graphql?,
        })
    }
}
