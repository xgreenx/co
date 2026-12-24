//! The list both sides write: the author's answers to `co pr link --answers`, and the reviewer's judgements in the
//! findings of `co verdict`.
//!
//! ```json
//! {"answers": [{"set": "calls", "place": 1, "question": "silent", "shown": "crates/x/src/net.rs:88"},
//!              {"set": "calls", "place": 1, "question": "refusing", "cannot": "the caller sends nothing"}]}
//! {"answers": [{"set": "calls", "place": 1, "question": "silent", "held": true},
//!              {"set": "calls", "place": 1, "question": "refusing", "finding": 2}]}
//! ```

use std::fmt;
use std::str::FromStr;

use serde::Deserialize;
use thiserror::Error;

use super::{Judgement, SetName};
use crate::findings::Line;
use crate::outside::QuestionName;

/// Why a file of answers does not read.
#[derive(Debug, Error)]
#[error("{0}")]
pub struct GivenAnswersError(#[from] serde_path_to_error::Error<serde_json::Error>);

/// The author's file.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct GivenAnswers {
    pub(crate) answers: Vec<Given>,
}

impl FromStr for GivenAnswers {
    type Err = GivenAnswersError;

    fn from_str(text: &str) -> Result<GivenAnswers, GivenAnswersError> {
        let mut json = serde_json::Deserializer::from_str(text);
        Ok(serde_path_to_error::deserialize(&mut json)?)
    }
}

/// One entry: the question it speaks of, by its set, the number of its place and its name, and what it says.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq)]
#[serde(try_from = "Fields")]
pub struct Given {
    pub(crate) set: SetName,
    pub(crate) place: usize,
    pub(crate) question: QuestionName,
    pub(crate) says: Says,
}

/// What an entry says: an author's grounds, or a reviewer's judgement.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum Says {
    Answer(GivenGrounds),
    Judgement(Judgement),
}

/// An answer's grounds as they are written.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum GivenGrounds {
    /// `file:line` at the head.
    Shown {
        /// The file.
        file: String,
        /// The line's number, from 1.
        line: usize,
    },
    /// Why the question can't arise.
    Cannot(Line),
}

/// An entry's fields as JSON holds them.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Fields {
    set: SetName,
    place: usize,
    question: QuestionName,
    shown: Option<Line>,
    cannot: Option<Line>,
    held: Option<bool>,
    finding: Option<usize>,
}

impl TryFrom<Fields> for Given {
    type Error = String;

    fn try_from(fields: Fields) -> Result<Given, String> {
        let says = match (fields.shown, fields.cannot, fields.held, fields.finding) {
            (Some(shown), None, None, None) => Says::Answer(shown.to_string().parse()?),
            (None, Some(why), None, None) => Says::Answer(GivenGrounds::Cannot(why)),
            (None, None, Some(true), None) => Says::Judgement(Judgement::Held),
            (None, None, None | Some(false), Some(finding)) => Says::Judgement(Judgement::Finding(finding)),
            _ => {
                return Err(
                    "an entry holds one of shown, cannot, held (true) and finding (the number of your finding)"
                        .to_owned(),
                );
            }
        };
        Ok(Given {
            set: fields.set,
            place: fields.place,
            question: fields.question,
            says,
        })
    }
}

impl FromStr for GivenGrounds {
    type Err = String;

    fn from_str(text: &str) -> Result<GivenGrounds, String> {
        let place = text.rsplit_once(':').and_then(|(file, line)| {
            let line = line.parse().ok().filter(|line| *line > 0)?;
            (!file.is_empty()).then(|| GivenGrounds::Shown {
                file: file.to_owned(),
                line,
            })
        });
        place.ok_or_else(|| format!("shown is one `file:line`, not {text:?}"))
    }
}

impl fmt::Display for Given {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "place {}, {} of {}", self.place, self.question, self.set)
    }
}
