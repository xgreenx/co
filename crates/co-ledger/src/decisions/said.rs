//! When the owner said a decision.

use co_core::At;
use jiff::{
    SignedDuration,
    Timestamp,
    civil::{
        DateTime,
        Time,
    },
    tz::TimeZone,
};
use serde::{
    Deserialize,
    Serialize,
};
use std::{
    fmt,
    str::FromStr,
};
use thiserror::Error;

use crate::day::Day;

/// When the owner said a decision, in UTC, the company's clock: a day, `2026-11-26`, or a time to the minute or second,
/// `2026-11-26T23:40Z`, its `Z` optional. Only these forms read, so each writes back as it was read.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Said {
    day: Day,
    time: Option<Clock>,
}

/// The time of day the owner said a decision at, as it was written.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Clock {
    time: Time,
    seconds: bool,
    zulu: bool,
}

/// A text that is none of the forms `--said` takes.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[error("--said {0:?} is no date or time: 2026-11-26 or 2026-11-26T23:40Z")]
pub struct SaidError(String);

impl Said {
    /// The moment, in UTC; none where only the day is known.
    pub fn moment(self) -> Option<At> {
        self.time?;
        let at = self.civil().to_zoned(TimeZone::UTC).ok()?;
        Some(at.timestamp().into())
    }

    /// The day and the time in UTC, midnight where only the day is known.
    pub fn civil(self) -> DateTime {
        let time = self.time.map_or(Time::midnight(), |clock| clock.time);
        self.day.date().to_datetime(time)
    }

    /// The day the owner said it on.
    pub fn day(self) -> Day {
        self.day
    }

    /// Whether the owner said it between `start` and `end`: a time at that moment, a day anywhere in its UTC day.
    pub fn between(self, start: Timestamp, end: Timestamp) -> bool {
        let Ok(from) = self.civil().to_zoned(TimeZone::UTC) else {
            // A day jiff cannot place in time lies past every moment the company's logs hold.
            return false;
        };
        let from = from.timestamp();
        let to = match self.time {
            Some(_) => Some(from),
            None => self.end(),
        };
        from <= end && to.is_none_or(|to| to > start)
    }

    /// The moment that its second, minute or day begins; none past every moment jiff knows.
    pub fn start(self) -> Option<Timestamp> {
        Some(self.civil().to_zoned(TimeZone::UTC).ok()?.timestamp())
    }

    /// The moment its last second, minute or day ends, whichever is the smallest written; none past every moment jiff knows.
    pub fn end(self) -> Option<Timestamp> {
        let start = self.start()?;
        let length = match self.time {
            Some(Clock { seconds: true, .. }) => SignedDuration::from_secs(1),
            Some(_) => SignedDuration::from_mins(1),
            None => SignedDuration::from_hours(24),
        };
        start.checked_add(length).ok()
    }

    /// As the ledger's lines print it: `2026-11-26 23:40`, or the day alone.
    pub fn short(self) -> String {
        match self.time {
            Some(clock) => format!("{} {}", self.day, clock.time.strftime("%H:%M")),
            None => self.day.to_string(),
        }
    }
}

impl fmt::Display for Said {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.day)?;
        if let Some(clock) = self.time {
            let form = if clock.seconds { "%H:%M:%S" } else { "%H:%M" };
            write!(f, "T{}", clock.time.strftime(form))?;
            if clock.zulu {
                f.write_str("Z")?;
            }
        }
        Ok(())
    }
}

impl FromStr for Said {
    type Err = SaidError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let error = || SaidError(text.to_owned());
        let (day, rest) = match text.split_once('T') {
            Some((day, rest)) => (day, Some(rest)),
            None => (text, None),
        };
        let day: Day = day.parse().map_err(|_| error())?;
        let time = match rest {
            None => None,
            Some(rest) => {
                let (rest, zulu) = match rest.strip_suffix('Z') {
                    Some(rest) => (rest, true),
                    None => (rest, false),
                };
                let parts: Vec<&str> = rest.split(':').collect();
                let two = |part: &str| match part.len() == 2
                    && part.bytes().all(|b| b.is_ascii_digit())
                {
                    true => part.parse::<i8>().ok(),
                    false => None,
                };
                let (hour, minute, second) = match parts[..] {
                    [hour, minute] => (two(hour), two(minute), Some(0)),
                    [hour, minute, second] => (two(hour), two(minute), two(second)),
                    _ => (None, None, None),
                };
                let (Some(hour), Some(minute), Some(second)) = (hour, minute, second)
                else {
                    return Err(error());
                };
                let time = Time::new(hour, minute, second, 0).map_err(|_| error())?;
                Some(Clock {
                    time,
                    seconds: parts.len() == 3,
                    zulu,
                })
            }
        };
        Ok(Said { day, time })
    }
}

impl From<At> for Said {
    /// The minute of `at`.
    fn from(at: At) -> Said {
        let time = Timestamp::from(at).to_zoned(TimeZone::UTC).datetime();
        Said {
            day: Day::from(time.date()),
            time: Some(Clock {
                time: Time::constant(time.hour(), time.minute(), 0, 0),
                seconds: false,
                zulu: true,
            }),
        }
    }
}

co_core::as_text!(Said);
