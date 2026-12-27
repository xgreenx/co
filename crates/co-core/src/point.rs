//! The points of the owner's decisions, and what is answered to one: built as he asked, changed, or left to another row.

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

/// A point of a decision, `P-0001.2`: its decision and its number there, from 1.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub struct PointId {
    /// The decision.
    pub decision: DecisionId,
    /// Its number among the decision's points.
    pub number: usize,
}

impl fmt::Display for PointId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}", self.decision, self.number)
    }
}

/// A text that is no point's id.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[error("`{0}` is no point: write its decision and its number there, such as `P-0001.2`")]
pub struct PointIdError(String);

impl Refuses for PointIdError {}

impl FromStr for PointId {
    type Err = PointIdError;

    fn from_str(text: &str) -> Result<PointId, PointIdError> {
        let refused = || PointIdError(text.to_owned());
        let (decision, number) = text.split_once('.').ok_or_else(refused)?;
        Ok(PointId {
            decision: decision.parse().map_err(|_| refused())?,
            number: number.parse().map_err(|_| refused())?,
        })
    }
}

/// What is answered to a point of the owner, before its work or in the review of the request that builds it. Whether the
/// owner agreed to a change is his answer to the question put to him, never part of this.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PointAnswer {
    /// Built as he asked.
    Asked,
    /// Built otherwise.
    Changed(Instead),
    /// Left to another row of the same task, which names the point's feature.
    In(Elsewhere),
}

/// What is built in place of the owner's words, and why.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Instead {
    /// What is built in their place.
    pub proposed: String,
    /// Why.
    pub why: String,
}

/// The row that builds a point, and why there.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Elsewhere {
    /// The row.
    pub row: String,
    /// Why.
    pub why: String,
}

impl PointAnswer {
    /// Refused where a text of it is blank.
    pub fn said(self) -> Result<PointAnswer, String> {
        let blank = |text: &str| text.trim().is_empty();
        match &self {
            PointAnswer::Changed(Instead { proposed, why }) if blank(proposed) || blank(why) => {
                Err("a changed point says what is built in place of the owner's words, `proposed`, and `why`".to_owned())
            }
            PointAnswer::In(Elsewhere { row, why }) if blank(row) || blank(why) => {
                Err("a point left to another row names the `row` and says `why`".to_owned())
            }
            PointAnswer::Asked | PointAnswer::Changed(_) | PointAnswer::In(_) => Ok(self),
        }
    }
}

impl fmt::Display for PointAnswer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PointAnswer::Asked => f.write_str("as asked"),
            PointAnswer::Changed(Instead { proposed, why }) => {
                write!(f, "changed: {proposed}; why: {why}")
            }
            PointAnswer::In(Elsewhere { row, why }) => write!(f, "in {row}: {why}"),
        }
    }
}
