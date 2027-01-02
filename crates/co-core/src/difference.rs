//! The ids of what stands against an order of the owner's: a difference, one thing that will be otherwise than it says, and a finding,
//! one thing of which a reader says so.

use std::{
    fmt,
    str::FromStr,
};

use serde::{
    Deserialize,
    Serialize,
};
use thiserror::Error;

use crate::{
    refusal::Refuses,
    row_id::DecisionId,
};

/// A difference from an order, `P-0001/d1`: the order and its number there, from 1.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(try_from = "String", into = "String")]
pub struct DifferenceId {
    /// The order.
    pub order: DecisionId,
    /// Its number among the order's differences.
    pub number: usize,
}

/// A text that is no difference's id.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[error("`{0}` is no difference: write its decision and its number from 1, `P-0001/d2`")]
pub struct DifferenceIdError(String);

impl Refuses for DifferenceIdError {}

impl fmt::Display for DifferenceId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/d{}", self.order, self.number)
    }
}

impl FromStr for DifferenceId {
    type Err = DifferenceIdError;

    fn from_str(text: &str) -> Result<DifferenceId, DifferenceIdError> {
        match numbered(text, "/d") {
            Some((order, number)) => Ok(DifferenceId { order, number }),
            None => Err(DifferenceIdError(text.to_owned())),
        }
    }
}

crate::as_text!(DifferenceId);

/// The order and the number that `text` holds before and behind `mark`, as an id is printed.
fn numbered(text: &str, mark: &str) -> Option<(DecisionId, usize)> {
    let (order, number) = text.split_once(mark)?;
    let (order, number) = (order.parse().ok()?, number.parse().ok()?);
    let is_printed = number > 0 && format!("{order}{mark}{number}") == text;
    is_printed.then_some((order, number))
}

/// A finding of the separate reader, `P-0001/f1`: the order whose words it holds a row against, and its number there, from 1.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(try_from = "String", into = "String")]
pub struct FindingId {
    /// The order.
    pub order: DecisionId,
    /// Its number among the findings on the order's rows.
    pub number: usize,
}

/// A text that is no finding's id.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[error("`{0}` is no finding: write its decision and its number from 1, `P-0001/f2`")]
pub struct FindingIdError(String);

impl Refuses for FindingIdError {}

impl fmt::Display for FindingId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/f{}", self.order, self.number)
    }
}

impl FromStr for FindingId {
    type Err = FindingIdError;

    fn from_str(text: &str) -> Result<FindingId, FindingIdError> {
        match numbered(text, "/f") {
            Some((order, number)) => Ok(FindingId { order, number }),
            None => Err(FindingIdError(text.to_owned())),
        }
    }
}

crate::as_text!(FindingId);
