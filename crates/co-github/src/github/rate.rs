//! What GitHub says of a login's limits in the head of each answer.

use std::{
    collections::BTreeMap,
    str::FromStr,
    sync::Mutex,
};

use co_core::Whole as _;
use jiff::{
    SignedDuration,
    Timestamp,
};

use crate::github::{
    counts::{
        Limit,
        Payer,
    },
    error::{
        GitHubError,
        RATE_LIMIT,
    },
    pause::Quota,
};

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

    /// Those of the head that `gh api --include` prints before an answer, which it takes out of `printed`.
    pub(crate) fn cut(printed: &mut String) -> Rate {
        const END: &str = "\r\n\r\n";
        let end = printed
            .starts_with("HTTP/")
            .then(|| printed.find(END).map(|at| at + END.len()));
        let Some(end) = end.flatten() else {
            return Rate::default();
        };
        let head: String = printed.drain(..end).collect();
        Rate::of(|name| {
            let mut headers = head.lines().filter_map(|line| line.split_once(':'));
            let (_, value) =
                headers.find(|(header, _)| header.eq_ignore_ascii_case(name))?;
            Some(value.trim())
        })
    }

    /// The refusal of `what` with `status` in GitHub's words `message`: one for a limit where it names a limit, or a time
    /// to come back at.
    pub(crate) fn refuses(
        &self,
        what: String,
        status: u16,
        message: String,
    ) -> GitHubError {
        let waits = self.until.is_some() || RATE_LIMIT.is_in(&message);
        if status == 429 || (status == 403 && waits) {
            return self.limits(what, status, message);
        }
        GitHubError::Refused {
            what,
            status,
            message,
        }
    }

    /// The refusal of `what` for a limit that is used up.
    pub(crate) fn limits(
        &self,
        what: String,
        status: u16,
        message: String,
    ) -> GitHubError {
        GitHubError::Limited {
            what,
            status,
            message,
            until: self.until,
        }
    }
}

/// What GitHub said last of each login's limits. It counts one login's calls of some routes apart from the others, each
/// count with a time of its own.
#[derive(Debug, Default)]
pub(crate) struct Rates(Mutex<BTreeMap<Payer, BTreeMap<Quota, Vec<Limit>>>>);

impl Rates {
    /// Notes what the head of an answer to the App on `account`, or to the login `gh` holds, said.
    pub(crate) fn note(&self, account: Option<&str>, rate: Rate) {
        if let Some((quota, limit)) = rate.limit {
            let mut told = self.0.lock().whole();
            let counters = told
                .entry(Payer::of(account))
                .or_default()
                .entry(quota)
                .or_default();
            limit.heard_among(counters);
        }
    }

    /// The limits of `payer` that answers told since this was last asked.
    pub(crate) fn take(&self, payer: &Payer) -> BTreeMap<Quota, Vec<Limit>> {
        self.0.lock().whole().remove(payer).unwrap_or_default()
    }
}
