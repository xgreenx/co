//! The points of the owner's decisions, and what is answered to one: built as he asked, changed, or left to another row.

use std::{
    fmt,
    num::ParseIntError,
    str::FromStr,
};

use serde::{
    Deserialize,
    Serialize,
};

use thiserror::Error;

use crate::{
    refusal::Refuses,
    row_id::{
        DecisionId,
        RowIdError,
    },
};

/// How the answer that a point is built as asked reads.
const AS_ASKED: &str = "as asked";
/// How the answer that a point was changed begins.
const CHANGED: &str = "changed: ";
/// What stands between what is built instead and why.
const WHY: &str = "; why: ";
/// How the answer that a point is built as a difference from the owner's order says begins, before its number.
const AGREED: &str = "agreed d";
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
    pub number: usize,
}

impl fmt::Display for PointId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}", self.decision, self.number)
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
    /// What is built in place of the owner's words; none where nothing is.
    pub fn proposed(&self) -> Option<&str> {
        match self {
            PointAnswer::Changed(Instead { proposed, .. }) => Some(proposed),
            PointAnswer::Asked | PointAnswer::In(_) => None,
        }
    }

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
            PointAnswer::Asked => f.write_str(AS_ASKED),
            PointAnswer::Changed(Instead { proposed, why }) => {
                write!(f, "{CHANGED}{proposed}{WHY}{why}")
            }
            PointAnswer::In(Elsewhere { row, why }) => write!(f, "{IN}{row}: {why}"),
        }
    }
}

/// A text that is no point's id.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum PointIdError {
    /// It has no number, or none from 1.
    #[error("`{0}` is no point: write its decision and its number from 1, `P-0001.2`")]
    Number(String),
    /// Its decision is none.
    #[error(transparent)]
    Decision(#[from] RowIdError),
    /// Its number is none.
    #[error("a point's number is none: {0}")]
    Digits(#[from] ParseIntError),
}

impl Refuses for PointIdError {}

impl FromStr for PointId {
    type Err = PointIdError;

    fn from_str(text: &str) -> Result<PointId, PointIdError> {
        let wrong = || PointIdError::Number(text.to_owned());
        let (decision, number) = text.split_once('.').ok_or_else(wrong)?;
        let point = PointId {
            decision: decision.parse()?,
            number: number.parse()?,
        };
        match point.number > 0 && point.to_string() == text {
            true => Ok(point),
            false => Err(wrong()),
        }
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

/// A text that is none of the three answers.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[error(
    "\"{0}\" answers no point: write `{AS_ASKED}`, `{CHANGED}<what is built instead>{WHY}<why>` or `{IN}<row>: <why>`"
)]
pub struct PointAnswerError(String);

/// As [`PointAnswer`] writes itself.
impl FromStr for PointAnswer {
    type Err = PointAnswerError;

    fn from_str(text: &str) -> Result<PointAnswer, PointAnswerError> {
        let text = text.trim();
        let changed = || {
            let (proposed, why) = text.strip_prefix(CHANGED)?.split_once(WHY)?;
            Some(PointAnswer::Changed(Instead {
                proposed: proposed.trim().to_owned(),
                why: why.trim().to_owned(),
            }))
        };
        let left = || {
            let (row, why) = text.strip_prefix(IN)?.split_once(':')?;
            Some(PointAnswer::In(Elsewhere {
                row: row.trim().to_owned(),
                why: why.trim().to_owned(),
            }))
        };
        let answer = match text {
            AS_ASKED => Some(PointAnswer::Asked),
            _ => changed().or_else(left),
        };
        answer
            .and_then(|answer| answer.said().ok())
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

/// What whoever builds a row says of a point, as a command takes it: an answer in words of its own, or that it is a difference
/// from the owner's order which stands already.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PointSays {
    /// This.
    Answer(PointAnswer),
    /// The difference of this number from the point's decision.
    Agreed(usize),
}

/// A point and what is said of it: `P-0001.2=agreed d1`, or as [`AnsweredPoint`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SaidPoint {
    /// The point.
    pub point: PointId,
    /// What is said of it.
    pub says: PointSays,
}

impl fmt::Display for SaidPoint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.says {
            PointSays::Answer(answer) => write!(f, "{}={answer}", self.point),
            PointSays::Agreed(number) => write!(f, "{}={AGREED}{number}", self.point),
        }
    }
}

impl FromStr for SaidPoint {
    type Err = AnsweredPointError;

    fn from_str(text: &str) -> Result<SaidPoint, AnsweredPointError> {
        let agreed = || {
            let (point, says) = text.split_once('=')?;
            let number: usize = says.trim().strip_prefix(AGREED)?.parse().ok()?;
            Some((point.trim(), number)).filter(|(_, number)| *number > 0)
        };
        if let Some((point, number)) = agreed() {
            return Ok(SaidPoint {
                point: point.parse()?,
                says: PointSays::Agreed(number),
            });
        }
        let AnsweredPoint { point, answer } = text.parse()?;
        Ok(SaidPoint {
            point,
            says: PointSays::Answer(answer),
        })
    }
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
