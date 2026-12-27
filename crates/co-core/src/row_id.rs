//! The id of a row in a ledger log: its letter and how many rows of that log were ever added when it was.

use serde::{
    Deserialize,
    Serialize,
};
use std::{
    fmt,
    str::FromStr,
};
use thiserror::Error;

/// A ledger row's id: the letter `KIND`, a dash and, in four or more digits, the count of the log's rows ever added
/// with it, so an id is never given twice, a closed row's included. Only the form co writes reads back, so each id
/// writes back as it was read.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(try_from = "String", into = "String")]
pub struct RowId<const KIND: char>(u32);

/// A decision's id.
pub type DecisionId = RowId<'P'>;

/// A reminder's id.
pub type ReminderId = RowId<'R'>;

/// A note's id.
pub type NoteId = RowId<'N'>;

/// A task question's id.
pub type QuestionId = RowId<'Q'>;

/// The id of the owner's word from the page.
pub type WordId = RowId<'W'>;

/// The number of a change in the task store.
pub type ChangeId = RowId<'C'>;

/// The id of a task as somebody gave it in a chat, before the store has it.
pub type ChatTaskId = RowId<'S'>;

/// A text that is no id of its log.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[error("{text:?} is no {kind}-… id: {kind}-0001 or later")]
pub struct RowIdError {
    /// The text read.
    text: String,
    /// The letter its log's ids carry.
    kind: char,
}

impl<const KIND: char> RowId<KIND> {
    /// The id the next row gets once `added` rows were ever added.
    pub fn after(added: u32) -> Self {
        Self(added + 1)
    }

    /// The id after this one.
    pub fn next(self) -> Self {
        Self::after(self.0)
    }

    /// The ids `text` names, in its order.
    pub fn named_in(text: &str) -> impl Iterator<Item = Self> {
        text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
            .filter_map(|word| word.parse().ok())
    }

    /// Which row of its log it is, counted from 1.
    pub fn number(self) -> u32 {
        self.0
    }
}

impl<const KIND: char> fmt::Display for RowId<KIND> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{KIND}-{:04}", self.0)
    }
}

impl<const KIND: char> FromStr for RowId<KIND> {
    type Err = RowIdError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let error = || RowIdError {
            text: text.to_owned(),
            kind: KIND,
        };
        let digits = text
            .strip_prefix(KIND)
            .and_then(|rest| rest.strip_prefix('-'))
            .filter(|digits| digits.bytes().all(|b| b.is_ascii_digit()))
            .ok_or_else(error)?;
        let id = digits.parse().map(Self).map_err(|_| error())?;
        match id.0 > 0 && id.to_string() == text {
            true => Ok(id),
            false => Err(error()),
        }
    }
}

impl<const KIND: char> TryFrom<String> for RowId<KIND> {
    type Error = RowIdError;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        text.parse()
    }
}

impl<const KIND: char> From<RowId<KIND>> for String {
    fn from(id: RowId<KIND>) -> Self {
        id.to_string()
    }
}
