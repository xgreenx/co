//! What went wrong in a row's work, and what its owner says of each when it ends the row.

use std::fmt;
use std::str::FromStr;

use co_core::{MetEnd, MetSaid, NoteId, Refusal, Refuses};
use thiserror::Error;

use crate::hindsight::Met;

/// What a single case begins with.
const ONCE: &str = "once";
/// The fewest words that say why something was a single case.
const FEWEST: usize = 4;

/// What a member says of one thing that went wrong, by its number: `1=N-0001`, or `2=once <why>`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MetAnswer {
    number: usize,
    pub(crate) said: MetSaid,
}

/// A text that says nothing of what went wrong.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[error(
    "{0:?} says nothing of what went wrong: `1=N-0001` for a note you wrote on it, or `1=once <why it was a single case>` \
     in at least {FEWEST} words"
)]
pub struct MetAnswerError(String);

impl Refuses for MetAnswerError {}

impl FromStr for MetAnswer {
    type Err = MetAnswerError;

    fn from_str(text: &str) -> Result<MetAnswer, MetAnswerError> {
        let refused = || MetAnswerError(text.to_owned());
        let (number, said) = text.split_once('=').ok_or_else(refused)?;
        let number = number.trim().parse().map_err(|_| refused())?;
        let said = said.trim();
        let said = match said.parse::<NoteId>() {
            Ok(note) => MetSaid::Note(note),
            Err(_) => {
                let why = said.strip_prefix(ONCE).ok_or_else(refused)?;
                if !why.starts_with(char::is_whitespace) || why.split_whitespace().count() < FEWEST {
                    return Err(refused());
                }
                MetSaid::Once(why.trim().to_owned())
            }
        };
        Ok(MetAnswer { number, said })
    }
}

impl fmt::Display for MetAnswer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.said {
            MetSaid::Note(note) => write!(f, "{}={note}", self.number),
            MetSaid::Once(why) => write!(f, "{}={ONCE} {why}", self.number),
        }
    }
}

/// What went wrong, each with its answer.
#[derive(Default)]
pub(crate) struct Asked(Vec<(Met, Option<MetSaid>)>);

impl Asked {
    /// How `answers` stand to what was `met`. Refused where one names a number that is not there, or one twice.
    pub(crate) fn of(met: Vec<Met>, answers: &[MetAnswer]) -> Result<Asked, Refusal> {
        let mut asked: Vec<(Met, Option<MetSaid>)> = met.into_iter().map(|met| (met, None)).collect();
        for MetAnswer { number, said } in answers {
            let Some((_, answer)) = number.checked_sub(1).and_then(|at| asked.get_mut(at)) else {
                return Err(Refusal::new(format!(
                    "--met {number}: `co` asks about no such number here."
                )));
            };
            if answer.replace(said.clone()).is_some() {
                return Err(Refusal::new(format!("--met answers twice for {number}.")));
            }
        }
        Ok(Asked(asked))
    }

    fn open(&self) -> impl Iterator<Item = (usize, &Met)> {
        let numbered = (1..).zip(&self.0);
        numbered.filter_map(|(number, (met, said))| said.is_none().then_some((number, met)))
    }

    /// Whether each has its answer.
    pub(crate) fn answered(&self) -> bool {
        self.open().next().is_none()
    }

    /// What the refused command lacks: a flag for each without an answer.
    pub(crate) fn lacks(&self) -> String {
        let lacks = self
            .open()
            .map(|(number, _)| format!(" --met \"{number}=<N-… or {ONCE} why>\""));
        lacks.collect()
    }

    /// Each with its answer, as the row's end records it.
    pub(crate) fn ends(self) -> Vec<MetEnd> {
        let ends = self.0.into_iter().filter_map(|(met, said)| {
            Some(MetEnd {
                what: met.to_string(),
                said: said?,
            })
        });
        ends.collect()
    }
}

/// Those without an answer, by number.
impl fmt::Display for Asked {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.open().try_for_each(|(number, met)| write!(f, "\n{number}. {met}"))
    }
}
