//! `times.toml`: how long a row of a plan may take, by its points, and what tells whoever takes it.

use std::{
    collections::BTreeMap,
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
use serde::Deserialize;
use thiserror::Error;

use crate::gripes::Minutes;

/// The settings' name in the build folder.
const TIMES: &str = "times.toml";

/// `times.toml`: the time of each number of points.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(try_from = "Written")]
pub struct Times(BTreeMap<Points, Minutes>);

/// The file as it is written.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Written {
    points: BTreeMap<String, String>,
}

/// A line of the file that gives no points a time.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
enum NoTime {
    /// A number that no row's work is given in.
    #[error("points: {0}")]
    Points(#[from] co_store::OffScale),
    /// A text that is no time.
    #[error("points {0}: {1:?} is no time, such as 45m or 1h30m")]
    Span(Points, String),
}

impl TryFrom<Written> for Times {
    type Error = NoTime;

    fn try_from(written: Written) -> Result<Times, NoTime> {
        let time = |(points, time): (String, String)| {
            let points: Points = points.parse()?;
            match time.parse() {
                Ok(minutes) => Ok((points, minutes)),
                Err(_) => Err(NoTime::Span(points, time)),
            }
        };
        Ok(Times(
            written
                .points
                .into_iter()
                .map(time)
                .collect::<Result<_, _>>()?,
        ))
    }
}

impl Times {
    /// The times of the company's settings; none where they hold no such file.
    pub fn of(build: &Build) -> Result<Option<Times>, ConfigError> {
        build.read_if_there(TIMES)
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
