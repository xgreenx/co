//! `fresh.toml`: after how many requests of others that a member judged its conversation ends, and how long a one at rest
//! goes on after its cache.

use std::{
    num::NonZeroU8,
    time::Duration,
};

use co_core::{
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
use serde::Deserialize;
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
}

impl Switches for FreshReviews {
    fn switches(&self) -> Positions {
        let FreshReviews {
            members,
            rest,
            after: _,
            latest: _,
        } = self;
        [("for", members.is_anybody()), ("rest", rest.is_some())]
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

impl FreshRest {
    /// Whether the cache holds the conversation no more at `now`, `last` being its last call; none for a short one.
    pub fn cold(self, last: LastCall, now: Timestamp) -> Option<bool> {
        let rested = now.duration_since(last.at);
        let gone = last.limited || rested.unsigned_abs() >= self.cached;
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
}

/// Numbers of reviews of which the latest comes first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
#[error("`latest` is {latest}, less than `after`, {after}")]
struct LatestFirst {
    after: NonZeroU8,
    latest: NonZeroU8,
}

impl TryFrom<Written> for FreshReviews {
    type Error = LatestFirst;

    fn try_from(written: Written) -> Result<FreshReviews, LatestFirst> {
        let Written {
            members,
            after,
            latest,
            rest,
        } = written;
        match latest < after {
            true => Err(LatestFirst { after, latest }),
            false => Ok(FreshReviews {
                members,
                after,
                latest,
                rest,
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
