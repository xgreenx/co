//! The points of the owner's decisions, and what is answered to one: as he asked, changed, or left to another row.

use std::{
    fmt,
    num::{
        NonZeroUsize,
        ParseIntError,
    },
    str::FromStr,
};

use serde::{
    Deserialize,
    Serialize,
};
use thiserror::Error;

use crate::row_id::{
    DecisionId,
    RowIdError,
};

/// How the answer that a point stays as asked reads.
const AS_ASKED: &str = "as asked";
/// How the answer that a point was changed begins.
const CHANGED: &str = "changed:";
/// What stands between what is built instead and why.
const BECAUSE: &str = " because ";
/// How the answer that another row builds a point begins.
const IN: &str = "in ";

/// A point of a decision, `P-0001.2`: its decision and its number there, from 1.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(try_from = "String", into = "String")]
pub struct PointId {
    /// The decision.
    pub decision: DecisionId,
    /// Its number among the decision's points.
    pub number: NonZeroUsize,
}

/// A text that is no point's id.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum PointIdError {
    /// It has no number.
    #[error("`{0}` is no point: write its decision and its number, `P-0001.2`")]
    Bare(String),
    /// Its decision is none.
    #[error(transparent)]
    Decision(#[from] RowIdError),
    /// Its number is none.
    #[error("a point's number counts from 1: {0}")]
    Number(#[from] ParseIntError),
}

impl fmt::Display for PointId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}", self.decision, self.number)
    }
}

impl FromStr for PointId {
    type Err = PointIdError;

    fn from_str(text: &str) -> Result<PointId, PointIdError> {
        let (decision, number) = text
            .split_once('.')
            .ok_or_else(|| PointIdError::Bare(text.to_owned()))?;
        Ok(PointId {
            decision: decision.parse()?,
            number: number.parse()?,
        })
    }
}

impl TryFrom<String> for PointId {
    type Error = PointIdError;

    fn try_from(text: String) -> Result<PointId, PointIdError> {
        text.parse()
    }
}

impl From<PointId> for String {
    fn from(id: PointId) -> String {
        id.to_string()
    }
}

/// What is answered to a point of the owner.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PointAnswer {
    /// It is as he asked.
    Asked,
    /// It is otherwise.
    Changed(Instead),
    /// Another row builds it.
    In(Elsewhere),
}

/// What stands in the place of what the owner asked.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Instead {
    /// What is built.
    pub proposed: String,
    /// Why.
    pub why: String,
}

/// The row that builds a point in place of the one that is asked.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Elsewhere {
    /// The row's id.
    pub row: String,
    /// Why.
    pub why: String,
}

/// A text that is none of the three answers.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[error(
    "\"{0}\" answers no point: write `{AS_ASKED}`, `{CHANGED} <what> because <why>` or `{IN}<row>: <why>`"
)]
pub struct PointAnswerError(String);

impl fmt::Display for PointAnswer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PointAnswer::Asked => f.write_str(AS_ASKED),
            PointAnswer::Changed(Instead { proposed, why }) => {
                write!(f, "{CHANGED} {proposed}{BECAUSE}{why}")
            }
            PointAnswer::In(Elsewhere { row, why }) => write!(f, "{IN}{row}: {why}"),
        }
    }
}

impl FromStr for PointAnswer {
    type Err = PointAnswerError;

    fn from_str(text: &str) -> Result<PointAnswer, PointAnswerError> {
        let text = text.trim();
        if text == AS_ASKED {
            return Ok(PointAnswer::Asked);
        }
        let said = |why: &str| (!why.trim().is_empty()).then(|| why.trim().to_owned());
        let changed = || {
            let (proposed, why) = text.strip_prefix(CHANGED)?.split_once(BECAUSE)?;
            Some(PointAnswer::Changed(Instead {
                proposed: said(proposed)?,
                why: said(why)?,
            }))
        };
        let left = || {
            let (row, why) = text.strip_prefix(IN)?.split_once(':')?;
            Some(PointAnswer::In(Elsewhere {
                row: said(row)?,
                why: said(why)?,
            }))
        };
        changed()
            .or_else(left)
            .ok_or_else(|| PointAnswerError(text.to_owned()))
    }
}

/// A point and its answer, as a command takes it: `P-0001.2=as asked`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AnsweredPoint {
    /// The point.
    pub point: PointId,
    /// The answer.
    pub answer: PointAnswer,
}

/// A text that is no point with its answer.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum AnsweredPointError {
    /// It has no `=`.
    #[error(
        "`{0}` answers no point: write `<point>=<answer>`, such as `P-0001.2={AS_ASKED}`"
    )]
    Bare(String),
    /// Its point is none.
    #[error(transparent)]
    Point(#[from] PointIdError),
    /// Its answer is none.
    #[error(transparent)]
    Answer(#[from] PointAnswerError),
}

impl fmt::Display for AnsweredPoint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}={}", self.point, self.answer)
    }
}

impl FromStr for AnsweredPoint {
    type Err = AnsweredPointError;

    fn from_str(text: &str) -> Result<AnsweredPoint, AnsweredPointError> {
        let (point, answer) = text
            .split_once('=')
            .ok_or_else(|| AnsweredPointError::Bare(text.to_owned()))?;
        Ok(AnsweredPoint {
            point: point.trim().parse()?,
            answer: answer.parse()?,
        })
    }
}
