//! `times.toml`: how long a row of a plan may take, by its points, what tells whoever takes it, and how long a call for a
//! review waits.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fmt,
};

use co_core::{
    Build,
    ConfigError,
};
use co_store::{
    Points,
    Row,
};
use jiff::Timestamp;
use serde::{
    Deserialize,
    Deserializer,
    de::Error as _,
};
use thiserror::Error;

use crate::gripes::Minutes;

/// The settings' name in the build folder.
const TIMES: &str = "times.toml";

/// `[points]` of `times.toml`: the time of each number of points.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(try_from = "BTreeMap<String, String>")]
pub struct Times(BTreeMap<Points, Minutes>);

/// The file as it is written.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Written {
    /// None in a company that times no row.
    points: Option<Times>,
    #[serde(default)]
    waits: Waits,
}

/// How long a call for a review waits for its readers, and a member for somebody else, by `[waits]`; a time that the file
/// leaves out is that of [`Waits::default`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Waits {
    /// Who took a seat has it alone for this long, and once as long again where they ask: without a verdict it is the whole
    /// role's again.
    #[serde(deserialize_with = "Waits::time")]
    pub seat: Minutes,
    /// Those who heard of an open seat have this long to take it before the next ones hear.
    #[serde(deserialize_with = "Waits::time")]
    pub next: Minutes,
    /// A seat stands open for this long after its last call before the lead hears of it.
    #[serde(deserialize_with = "Waits::time")]
    pub alone: Minutes,
    /// This long after the call the drafts of a design go out, whoever's is missing.
    #[serde(deserialize_with = "Waits::time")]
    pub draft: Minutes,
    /// A member whose piece waits for somebody else has it alone for this long before it may take another.
    #[serde(deserialize_with = "Waits::time")]
    pub stuck: Minutes,
}

/// When the members that stay with a waiting row may take another one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WaitsEnd {
    /// The moment it was read at: each end is after it.
    pub at: Timestamp,
    /// Each end, with the session of its member.
    pub ends: BTreeSet<(Timestamp, String)>,
}

impl Default for Waits {
    fn default() -> Waits {
        Waits {
            seat: Minutes(15),
            next: Minutes(3),
            alone: Minutes(20),
            draft: Minutes(30),
            stuck: Minutes(15),
        }
    }
}

impl Waits {
    /// Those of the company's settings.
    pub fn of(build: &Build) -> Result<Waits, ConfigError> {
        let written: Option<Written> = build.read_if_there(TIMES)?;
        Ok(written.map(|written| written.waits).unwrap_or_default())
    }

    /// A time as the file writes it, such as `15m`.
    fn time<'de, D: Deserializer<'de>>(text: D) -> Result<Minutes, D::Error> {
        String::deserialize(text)?.parse().map_err(D::Error::custom)
    }
}

/// A line of the file that gives no points a time.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum NoTime {
    /// A number that no row's work is given in.
    #[error("points: {0}")]
    Points(#[from] co_store::OffScale),
    /// A text that is no time.
    #[error("points {0}: {1:?} is no time, such as 45m or 1h30m")]
    Span(Points, String),
}

impl TryFrom<BTreeMap<String, String>> for Times {
    type Error = NoTime;

    fn try_from(written: BTreeMap<String, String>) -> Result<Times, NoTime> {
        let time = |(points, time): (String, String)| {
            let points: Points = points.parse()?;
            match time.parse() {
                Ok(minutes) => Ok((points, minutes)),
                Err(_) => Err(NoTime::Span(points, time)),
            }
        };
        Ok(Times(
            written.into_iter().map(time).collect::<Result<_, _>>()?,
        ))
    }
}

impl Times {
    /// The times of the company's settings; none where they time no row.
    pub fn of(build: &Build) -> Result<Option<Times>, ConfigError> {
        let written: Option<Written> = build.read_if_there(TIMES)?;
        Ok(written.and_then(|written| written.points))
    }

    /// The time of a row of `points`.
    pub fn time(&self, points: Points) -> Option<Minutes> {
        self.0.get(&points).copied()
    }

    /// The time for `rows` together.
    pub fn given<'r>(&self, rows: impl IntoIterator<Item = &'r Row>) -> TimeGiven {
        let mut given = TimeGiven::default();
        for row in rows {
            match row.points.and_then(|points| self.time(points)) {
                Some(Minutes(minutes)) => {
                    given.minutes.0 = given.minutes.0.saturating_add(minutes)
                }
                None => given.without.push(row.id().to_owned()),
            }
        }
        given
    }
}

/// How long the rows of one take may take together. It reads as what tells their taker.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TimeGiven {
    /// The sum of those whose points have a time.
    pub minutes: Minutes,
    /// The others, by their short names.
    pub without: Vec<String>,
}

impl fmt::Display for TimeGiven {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.minutes > Minutes::default() {
            writeln!(
                f,
                "You have {} to finish this task. Choose the way of work that delivers the task in time or earlier, with \
                 best performance and perfect or almost perfect quality.",
                self.minutes
            )?;
        }
        if !self.without.is_empty() {
            writeln!(
                f,
                "`{TIMES}` has no time for the points of {}.",
                self.without.join(", ")
            )?;
        }
        Ok(())
    }
}
