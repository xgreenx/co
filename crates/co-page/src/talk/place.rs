//! Where an entry stands in a talk.

use std::fmt;
use std::str::FromStr;

use co_core::{At, DecisionId, WordId};
use co_ledger::Day;
use co_messages::messages::record::MessageId;
use jiff::Timestamp;
use jiff::civil::DateTime;
use jiff::tz::TimeZone;
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// An entry's key in the order of its talk: its moment in UTC, then its number in the log it comes from. No two entries
/// of a talk have the same.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Place {
    at: DateTime,
    number: Number,
}

/// Which line of which log an entry comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Number {
    /// A line of the task's `intake.md`, from 1.
    Line(usize),
    /// A decision.
    Decision(DecisionId),
    /// A word of the owner's.
    Word(WordId),
    /// A message.
    Message(MessageId),
}

/// A text that is no place.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[error("{0:?} is no place in a talk: 2026-12-17T09:30:00/W-0001")]
pub struct PlaceError(String);

impl Place {
    /// The place of the entry `number` of the moment `at`, in UTC.
    pub(super) fn new(at: DateTime, number: Number) -> Place {
        Place { at, number }
    }

    /// The place of the entry `number` that a log wrote down at `at`.
    pub(super) fn logged(at: At, number: Number) -> Place {
        Place::new(TimeZone::UTC.to_datetime(Timestamp::from(at)), number)
    }

    /// Its day, in UTC.
    pub(super) fn day(self) -> Day {
        self.at.date().into()
    }
}

impl fmt::Display for Place {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/", self.at)?;
        match self.number {
            Number::Line(line) => write!(f, "{line}"),
            Number::Decision(id) => write!(f, "{id}"),
            Number::Word(id) => write!(f, "{id}"),
            Number::Message(id) => write!(f, "{id}"),
        }
    }
}

impl FromStr for Place {
    type Err = PlaceError;

    fn from_str(text: &str) -> Result<Place, PlaceError> {
        let read = || {
            let (at, number) = text.split_once('/')?;
            let line = || number.parse().ok().map(Number::Line);
            let decision = || number.parse().ok().map(Number::Decision);
            let word = || number.parse().ok().map(Number::Word);
            let message = || number.parse().ok().map(Number::Message);
            let number = line().or_else(decision).or_else(word).or_else(message)?;
            Some(Place::new(at.parse().ok()?, number))
        };
        read().ok_or_else(|| PlaceError(text.to_owned()))
    }
}

impl TryFrom<String> for Place {
    type Error = PlaceError;

    fn try_from(text: String) -> Result<Place, PlaceError> {
        text.parse()
    }
}

impl From<Place> for String {
    fn from(place: Place) -> String {
        place.to_string()
    }
}
