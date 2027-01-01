//! Where an entry stands in a talk or in the history of a task.

use std::{
    collections::BTreeMap,
    fmt,
    mem,
    str::FromStr,
};

use co_core::{
    At,
    DecisionId,
    PullRequestRef,
    Refusal,
    WordId,
};
use co_ledger::{
    Day,
    decisions::EntryId,
};
use co_messages::messages::record::MessageId;
use jiff::{
    Timestamp,
    civil::DateTime,
    tz::TimeZone,
};
use serde::{
    Deserialize,
    Serialize,
};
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
    /// A message of the owner's from a chat.
    Said(EntryId),
    /// A pull request.
    PullRequest(PullRequestRef),
    /// An item of the owner's list, one that left it too.
    Item(u32),
    /// A member's note: which event of the task's log it is, from 0.
    Note(usize),
    /// The end of a row: which event of the task's log it is, from 0.
    End(usize),
}

/// What stands before an item's number, which a line's has not.
const ITEM: &str = "item-";
/// What stands before a note's.
const NOTE: &str = "note-";
/// What stands before that of a row's end.
const END: &str = "end-";
/// What stands before the id of a message from a chat.
const SAID: &str = "said-";

/// A part of a talk or of a task's history.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PartOf<E> {
    /// Its entries, the newest first.
    pub entries: Vec<E>,
    /// The `before` of the ask that goes on where this part ends; none at the first entry.
    pub next: Option<Place>,
    /// How many more entries this part has that the page may not show.
    pub hidden: usize,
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

    /// Its moment, for the entry of a log.
    pub(crate) fn at(&self) -> At {
        TimeZone::UTC
            .to_timestamp(self.at)
            .map_or_else(|_| Timestamp::UNIX_EPOCH.into(), At::from)
    }

    /// Whether its moment is still to come at `now`, also one that lies past every timestamp.
    pub(crate) fn comes_after(&self, now: Timestamp) -> bool {
        self.at > TimeZone::UTC.to_datetime(now)
    }

    /// Its day, in UTC.
    pub(crate) fn day(&self) -> Day {
        self.at.date().into()
    }

    /// The newest `most` of `all` below `before` that `show` shows, the newest first. The part ends at an entry it
    /// shows: `next` never names a hidden one, and each hidden one counts in one part alone.
    pub(crate) fn part<T, E>(
        all: BTreeMap<Place, T>,
        before: Option<&Place>,
        most: usize,
        mut show: impl FnMut(&Place, T) -> Result<Option<E>, Refusal>,
    ) -> Result<PartOf<E>, Refusal> {
        let below = |place: &Place| before.is_none_or(|before| place < before);
        let mut part = PartOf {
            entries: Vec::new(),
            next: None,
            hidden: 0,
        };
        let (mut last, mut passed) = (None, 0);
        for (place, piece) in all.into_iter().rev().filter(|(place, _)| below(place)) {
            match show(&place, piece)? {
                None => passed += 1,
                Some(_) if part.entries.len() == most => {
                    part.next = last;
                    return Ok(part);
                }
                Some(entry) => {
                    part.entries.push(entry);
                    part.hidden += mem::take(&mut passed);
                    last = Some(place);
                }
            }
        }
        part.hidden += passed;
        Ok(part)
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
            Number::Said(id) => write!(f, "{SAID}{id}"),
            Number::Item(n) => write!(f, "{ITEM}{n}"),
            Number::Note(line) => write!(f, "{NOTE}{line}"),
            Number::End(line) => write!(f, "{END}{line}"),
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
            let item = || number.strip_prefix(ITEM)?.parse().ok().map(Number::Item);
            let note = || number.strip_prefix(NOTE)?.parse().ok().map(Number::Note);
            let end = || number.strip_prefix(END)?.parse().ok().map(Number::End);
            let said = || number.strip_prefix(SAID)?.parse().ok().map(Number::Said);
            let logged = line().or_else(decision).or_else(word).or_else(message);
            let number = logged
                .or_else(pull)
                .or_else(item)
                .or_else(note)
                .or_else(end)
                .or_else(said)?;
            Some(Place::new(at.parse().ok()?, number))
        };
        read().ok_or_else(|| PlaceError(text.to_owned()))
    }
}

co_core::as_text!(Place);
