//! Why a line of the owner's words in a task's intake holds no decision.

use std::{
    fmt,
    str::FromStr,
};

use co_core::DecisionId;
use serde::{
    Deserialize,
    Serialize,
};
use thiserror::Error;

/// Why a line of the owner's words holds no decision of its own.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub enum Because {
    /// It only asks: `question`.
    Question,
    /// It says yes to a decision the ledger holds: `confirms P-0001`.
    Confirms(DecisionId),
    /// A rule kept outside the ledger holds it: `rule <where>`, such as `rule D-12`.
    Rule(String),
}

/// A text that is none of `question`, `confirms P-…` and `rule <where>`.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[error("--because {0:?}: say `question`, `confirms P-…` or `rule <where>`")]
pub struct BecauseError(String);

impl FromStr for Because {
    type Err = BecauseError;

    fn from_str(text: &str) -> Result<Because, BecauseError> {
        let error = || BecauseError(text.to_owned());
        let (kind, rest) = text
            .trim()
            .split_once(' ')
            .map_or((text.trim(), ""), |(kind, rest)| (kind, rest.trim()));
        match (kind, rest) {
            ("question", "") => Ok(Because::Question),
            ("confirms", id) => id.parse().map(Because::Confirms).map_err(|_| error()),
            ("rule", place) if !place.is_empty() => Ok(Because::Rule(place.to_owned())),
            _ => Err(error()),
        }
    }
}

impl fmt::Display for Because {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Because::Question => write!(f, "question"),
            Because::Confirms(id) => write!(f, "confirms {id}"),
            Because::Rule(place) => write!(f, "rule {place}"),
        }
    }
}

co_core::as_text!(Because);

/// The word of one person that a line of the owner's words holds no decision.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mark {
    /// Why it holds none.
    pub because: Because,
    /// Who said so.
    pub by: String,
}

impl fmt::Display for Mark {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "said by {} to hold no decision: {}",
            self.by, self.because
        )
    }
}
