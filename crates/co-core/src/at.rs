//! A moment co records in its task and message logs, such as an event's `at`.

use jiff::civil::DateTime;
use jiff::fmt::strtime;
use jiff::tz::{Offset, TimeZone};
use jiff::{Error as TimeError, RoundMode, Timestamp, TimestampRound, Unit};
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::ops::{Add, Sub};
use std::str::FromStr;
use std::time::Duration;
use thiserror::Error;

/// How co reads a moment: to the second, with or without a fraction, and its offset.
const READ: &str = "%Y-%m-%dT%H:%M:%S%.f%:z";

/// How co writes a moment to the second.
const SECONDS: &str = "%Y-%m-%dT%H:%M:%S%:z";

/// How co writes a moment with microseconds.
const MICROSECONDS: &str = "%Y-%m-%dT%H:%M:%S%.6f%:z";

/// How a text names a moment to the minute.
const MINUTES: &str = "%Y-%m-%d %H:%M";

/// A moment co records in its task and message logs, in one form: `2026-12-17T10:33:00+00:00`,
/// or `2026-12-17T10:33:00.482113+00:00` for the roster's holds and revokes. Each one it reads writes back the same.
/// Stamps other programs write, with a `Z`, to the minute or with three digits of fraction, are no `At`. Two moments
/// are equal when they name the same instant, whatever their offsets.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct At {
    instant: Timestamp,
    offset: Offset,
}

/// A text that is no moment in co's form.
#[derive(Debug, Error)]
pub enum AtError {
    /// The text names no moment.
    #[error("{text:?} is no time")]
    Unread {
        /// The text read.
        text: String,
        /// Why it names no moment.
        source: TimeError,
    },
    /// The text names a moment, but co writes that moment otherwise, such as a year with a sign or a fraction of
    /// zero.
    #[error("{text:?} is written {written:?}")]
    Unwritten {
        /// The text read.
        text: String,
        /// How co writes its moment.
        written: String,
    },
}

impl At {
    /// The moment to the microsecond, in UTC, as the roster writes its holds and revokes.
    pub fn exact(moment: Timestamp) -> At {
        At {
            instant: moment,
            offset: Offset::UTC,
        }
        .at(moment, Unit::Microsecond)
    }

    /// The day and the time of day at the offset it is written at.
    pub fn civil(self) -> DateTime {
        self.offset.to_datetime(self.instant)
    }

    /// `instant` rounded down to `unit`, at this moment's offset.
    fn at(self, instant: Timestamp, unit: Unit) -> Self {
        let floor = TimestampRound::new().smallest(unit).mode(RoundMode::Floor);
        Self {
            instant: instant.round(floor).unwrap_or(instant),
            offset: self.offset,
        }
    }

    /// The unit this moment is written to: microseconds when it has a fraction, else seconds.
    fn unit(self) -> Unit {
        match self.instant.subsec_nanosecond() {
            0 => Unit::Second,
            _ => Unit::Microsecond,
        }
    }
}

impl From<Timestamp> for At {
    /// The moment to the second, in UTC, as co's logs write a new event's `at`; a moment before 1970 rounds down.
    fn from(moment: Timestamp) -> Self {
        Self {
            instant: moment,
            offset: Offset::UTC,
        }
        .at(moment, Unit::Second)
    }
}

impl From<At> for Timestamp {
    /// The instant it names, whatever offset it is written at.
    fn from(at: At) -> Self {
        at.instant
    }
}

impl FromStr for At {
    type Err = AtError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let unread = |source| AtError::Unread {
            text: text.to_owned(),
            source,
        };
        let parsed = strtime::parse(READ, text).map_err(unread)?;
        let at = Self {
            instant: parsed.to_timestamp().map_err(unread)?,
            offset: parsed.offset().unwrap_or(Offset::UTC),
        };
        let written = at.to_string();
        match written == text {
            true => Ok(at),
            false => Err(AtError::Unwritten {
                text: text.to_owned(),
                written,
            }),
        }
    }
}

impl TryFrom<String> for At {
    type Error = AtError;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        text.parse()
    }
}

impl fmt::Display for At {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let written = match self.unit() {
            Unit::Second => SECONDS,
            _ => MICROSECONDS,
        };
        write!(
            f,
            "{}",
            self.instant.to_zoned(TimeZone::fixed(self.offset)).strftime(written)
        )
    }
}

impl From<At> for String {
    fn from(at: At) -> Self {
        at.to_string()
    }
}

impl PartialEq for At {
    fn eq(&self, other: &Self) -> bool {
        self.instant == other.instant
    }
}

impl Eq for At {}

impl PartialOrd for At {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for At {
    fn cmp(&self, other: &Self) -> Ordering {
        self.instant.cmp(&other.instant)
    }
}

impl Hash for At {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.instant.hash(state);
    }
}

impl Add<Duration> for At {
    type Output = Self;

    /// The moment `span` later, at the same offset and to the same unit; past the last moment `jiff` holds, that
    /// moment.
    fn add(self, span: Duration) -> Self {
        self.at(self.instant.checked_add(span).unwrap_or(Timestamp::MAX), self.unit())
    }
}

impl Sub<Duration> for At {
    type Output = Self;

    /// The moment `span` earlier, at the same offset and to the same unit; before the first moment `jiff` holds,
    /// that moment.
    fn sub(self, span: Duration) -> Self {
        self.at(self.instant.checked_sub(span).unwrap_or(Timestamp::MIN), self.unit())
    }
}

/// A moment to the minute, in UTC, as a text names it: `2026-12-17 10:33`. The text says that it is UTC.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Minute(pub Timestamp);

impl From<At> for Minute {
    fn from(at: At) -> Self {
        Minute(at.into())
    }
}

impl fmt::Display for Minute {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0.strftime(MINUTES))
    }
}
