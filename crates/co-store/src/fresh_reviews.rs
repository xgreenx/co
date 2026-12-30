//! `fresh.toml`: after how many requests of others that a member judged its conversation ends, how long a one at rest goes on
//! after its cache, and how long a team lead's grows.

use std::{
    num::NonZeroU8,
    time::Duration,
};

use co_core::{
    At,
    Build,
    ConfigError,
    ForWhom,
    Positions,
    Switches,
};
use jiff::{
    Timestamp,
    fmt::serde::unsigned_duration,
};
use serde::{
    Deserialize,
    Serialize,
};
use thiserror::Error;

/// The settings' name in the build folder.
const FRESH: &str = "fresh.toml";

/// `fresh.toml`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(try_from = "Written")]
pub struct FreshReviews {
    /// Whose.
    pub members: ForWhom,
    /// The number, between two reviews.
    pub after: NonZeroU8,
    /// The number from which a review still under way holds nothing back; no less than the other.
    pub latest: NonZeroU8,
    /// When a member at rest begins an empty conversation; never where the company does not say.
    pub rest: Option<FreshRest>,
    /// When a team lead begins an empty conversation; never where the company does not say.
    pub leads: Option<FreshLeads>,
}

impl Switches for FreshReviews {
    fn switches(&self) -> Positions {
        let FreshReviews {
            members,
            rest,
            leads,
            after: _,
            latest: _,
        } = self;
        [
            ("for", members.is_anybody()),
            ("rest", rest.is_some()),
            (
                "rest.summed_before",
                rest.is_some_and(|rest| rest.summed_before.is_some()),
            ),
            ("leads", leads.is_some()),
        ]
        .map(|(key, is_on)| (key.to_owned(), is_on.into()))
        .into()
    }
}

/// `[rest]`: the conversation of a member at rest that costs more to read again than to begin anew.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FreshRest {
    /// The tokens above which.
    pub over: u64,
    /// How long after its last call the cache holds it.
    #[serde(deserialize_with = "unsigned_duration::required::deserialize")]
    pub cached: Duration,
    /// How long before the cache ends an unfinished action's summary is asked for; never where the company does not say.
    #[serde(default, deserialize_with = "unsigned_duration::optional::deserialize")]
    pub summed_before: Option<Duration>,
}

/// `[leads]`: the conversation of a team lead that is too long to read again at each call.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FreshLeads {
    /// The tokens above which.
    pub over: u64,
}

/// The last call of the model in a member's conversation.
#[derive(Clone, Copy, Debug)]
pub struct LastCall {
    /// The tokens that the model read in it.
    pub tokens: u64,
    /// When it answered.
    pub at: Timestamp,
    /// Whether an account reached its limit after it: another one, whose cache does not hold the conversation, may serve
    /// the next call.
    pub limited: bool,
}

/// How long the cache holds a conversation after its last call.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Cache {
    /// Until then.
    Until(At),
    /// An account reached its limit since, so another one, whose cache holds nothing of it, may serve the next call.
    Limited,
}

impl FreshRest {
    /// How long the cache holds the conversation whose last call was `last`.
    pub fn cache(self, last: LastCall) -> Cache {
        match last.limited {
            true => Cache::Limited,
            false => Cache::Until(
                last.at
                    .checked_add(self.cached)
                    .unwrap_or(Timestamp::MAX)
                    .into(),
            ),
        }
    }

    /// Whether the cache holds the conversation no more at `now`, `last` being its last call; none for a short one.
    pub fn cold(self, last: LastCall, now: Timestamp) -> Option<bool> {
        let gone = match self.cache(last) {
            Cache::Until(end) => Timestamp::from(end) <= now,
            Cache::Limited => true,
        };
        (last.tokens > self.over).then_some(gone)
    }
}

/// The file as it is written.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Written {
    #[serde(rename = "for")]
    members: ForWhom,
    after: NonZeroU8,
    latest: NonZeroU8,
    #[serde(default)]
    rest: Option<FreshRest>,
    #[serde(default)]
    leads: Option<FreshLeads>,
}

/// Why the numbers of the file do not go together.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
enum Amiss {
    /// The latest number of reviews comes first.
    #[error("`latest` is {latest}, less than `after`, {after}")]
    LatestFirst { after: NonZeroU8, latest: NonZeroU8 },
    /// A summary would be asked for as soon as a turn ends.
    #[error("`summed_before` is {before:?}, no less than `cached`, {cached:?}")]
    SummedAtOnce { before: Duration, cached: Duration },
}

impl TryFrom<Written> for FreshReviews {
    type Error = Amiss;

    fn try_from(written: Written) -> Result<FreshReviews, Amiss> {
        let Written {
            members,
            after,
            latest,
            rest,
            leads,
        } = written;
        if let Some(FreshRest {
            cached,
            summed_before: Some(before),
            ..
        }) = rest
            && before >= cached
        {
            return Err(Amiss::SummedAtOnce { before, cached });
        }
        match latest < after {
            true => Err(Amiss::LatestFirst { after, latest }),
            false => Ok(FreshReviews {
                members,
                after,
                latest,
                rest,
                leads,
            }),
        }
    }
}

impl FreshReviews {
    /// The rule of the company's settings; none where they hold no such file.
    pub fn of(build: &Build) -> Result<Option<FreshReviews>, ConfigError> {
        build.read_if_there(FRESH)
    }
}
