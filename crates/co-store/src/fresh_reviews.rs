//! `fresh.toml`: how long the cache holds a conversation, when its summaries are asked for before that ends, and how long a
//! team lead's grows.

use std::time::Duration;

use co_core::{
    At,
    Build,
    ConfigError,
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
    de::IgnoredAny,
};
use thiserror::Error;

/// The settings' name in the build folder.
const FRESH: &str = "fresh.toml";

/// `fresh.toml`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(try_from = "Written")]
pub struct FreshReviews {
    /// How long the cache holds a conversation; not known where the company does not say.
    pub rest: Option<FreshRest>,
    /// When a team lead begins an empty conversation; never where the company does not say.
    pub leads: Option<FreshLeads>,
}

impl Switches for FreshReviews {
    fn switches(&self) -> Positions {
        let FreshReviews { rest, leads } = self;
        [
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

/// `[rest]`: the cache of a conversation while its chat rests.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(from = "WrittenRest")]
pub struct FreshRest {
    /// How long after its last call the cache holds it.
    pub cached: Duration,
    /// How long before the cache ends an unfinished action's summary is asked for; never where the company does not say.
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
}

/// The file as it is written. Versions before this one refuse it without `for`, `after` and `latest`, which say nothing here.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Written {
    #[serde(default, rename = "for")]
    _members: IgnoredAny,
    #[serde(default, rename = "after")]
    _after: IgnoredAny,
    #[serde(default, rename = "latest")]
    _latest: IgnoredAny,
    #[serde(default)]
    rest: Option<FreshRest>,
    #[serde(default)]
    leads: Option<FreshLeads>,
}

/// `[rest]` as it is written. Versions before this one refuse it without `over`, which says nothing here.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WrittenRest {
    #[serde(default, rename = "over")]
    _over: IgnoredAny,
    #[serde(deserialize_with = "unsigned_duration::required::deserialize")]
    cached: Duration,
    #[serde(default, deserialize_with = "unsigned_duration::optional::deserialize")]
    summed_before: Option<Duration>,
}

impl From<WrittenRest> for FreshRest {
    fn from(written: WrittenRest) -> FreshRest {
        let WrittenRest {
            _over,
            cached,
            summed_before,
        } = written;
        FreshRest {
            cached,
            summed_before,
        }
    }
}

/// Why the numbers of the file do not go together.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
enum Amiss {
    /// A summary would be asked for as soon as a turn ends.
    #[error("`summed_before` is {before:?}, no less than `cached`, {cached:?}")]
    SummedAtOnce { before: Duration, cached: Duration },
}

impl TryFrom<Written> for FreshReviews {
    type Error = Amiss;

    fn try_from(written: Written) -> Result<FreshReviews, Amiss> {
        let Written { rest, leads, .. } = written;
        if let Some(FreshRest {
            cached,
            summed_before: Some(before),
            ..
        }) = rest
            && before >= cached
        {
            return Err(Amiss::SummedAtOnce { before, cached });
        }
        Ok(FreshReviews { rest, leads })
    }
}

impl FreshReviews {
    /// The rule of the company's settings; none where they hold no such file.
    pub fn of(build: &Build) -> Result<Option<FreshReviews>, ConfigError> {
        build.read_if_there(FRESH)
    }
}
