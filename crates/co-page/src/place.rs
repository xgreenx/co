//! Where an entry stands in a talk or in the history of a task.

use std::collections::BTreeMap;
use std::fmt;
use std::str::FromStr;

use co_core::{At, DecisionId, PullRequestRef, WordId};
use co_ledger::Day;
use co_messages::messages::record::MessageId;
use jiff::Timestamp;
use jiff::civil::DateTime;
use jiff::tz::TimeZone;
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// An entry's key in the order of its talk or history: its moment in UTC, then its number in the log it comes from. No
/// two entries of one have the same.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Place {
    at: DateTime,
    number: Number,
}

/// Which line of which log an entry comes from.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Number {
    /// A line of the task's `intake.md`, from 1.
    Line(usize),
    /// A decision.
    Decision(DecisionId),
    /// A word of the owner's.
    Word(WordId),
    /// A message.
    Message(MessageId),
    /// A pull request.
    PullRequest(PullRequestRef),
}

/// A text that is no place.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[error("{0:?} is no place of an entry: 2026-12-17T09:30:00/W-0001")]
pub struct PlaceError(String);

impl Place {
    /// The place of the entry `number` of the moment `at`, in UTC.
    pub(crate) fn new(at: DateTime, number: Number) -> Place {
        Place { at, number }
    }

    /// The place of the entry `number` that a log wrote down at `at`.
    pub(crate) fn logged(at: At, number: Number) -> Place {
        Place::new(TimeZone::UTC.to_datetime(Timestamp::from(at)), number)
    }

    /// Its day, in UTC.
    pub(crate) fn day(&self) -> Day {
        self.at.date().into()
    }

    /// The newest `most` of `all` below `before`, the newest first, and the `before` of the part that goes on there.
    pub(crate) fn part<T>(
        all: BTreeMap<Place, T>,
        before: Option<&Place>,
        most: usize,
    ) -> (Vec<(Place, T)>, Option<Place>) {
        let below = |place: &Place| before.is_none_or(|before| place < before);
        let mut rest = all.into_iter().rev().filter(|(place, _)| below(place));
        let part: Vec<(Place, T)> = rest.by_ref().take(most).collect();
        let next = rest.next().and(part.last()).map(|(place, _)| place.clone());
        (part, next)
    }
}

impl fmt::Display for Place {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/", self.at)?;
        match &self.number {
            Number::Line(line) => write!(f, "{line}"),
            Number::Decision(id) => write!(f, "{id}"),
            Number::Word(id) => write!(f, "{id}"),
            Number::Message(id) => write!(f, "{id}"),
            Number::PullRequest(pr) => write!(f, "{pr}"),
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
            let pull = || number.parse().ok().map(Number::PullRequest);
            let number = line().or_else(decision).or_else(word).or_else(message).or_else(pull)?;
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
