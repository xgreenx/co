//! What went wrong in a row's work, and what its owner says of each when it ends the row.

use std::{
    fmt,
    str::FromStr,
};

use co_core::{
    NoteId,
    Refusal,
    Refuses,
};
use co_ledger::gripes::GripeId;
use thiserror::Error;

use crate::hindsight::Met;

/// What a single case begins with.
const ONCE: &str = "once";
/// What a fault begins with.
const FAULT: &str = "fault";
/// What a fault that no gripe on the list names begins with.
const NEW: &str = "new fault";
/// The fewest words of an answer in words.
const FEWEST: usize = 4;

/// What a member says of one thing that went wrong, by its number: `1=N-0001`, `2=fault <one line>` or `3=once <why>`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MetAnswer {
    number: usize,
    saying: Saying,
}

/// What keeps a thing that went wrong from the next member.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Saying {
    /// A note the member wrote.
    Note(NoteId),
    /// This gripe on the list, named once more.
    Gripe(GripeId),
    /// This fault, as the list of gripes gets it.
    Fault(String),
    /// This fault, which is none of the near ones on the list.
    New(String),
    /// Nothing: it was a single case, for this reason.
    Once(String),
}

impl fmt::Display for Saying {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Saying::Note(note) => note.fmt(f),
            Saying::Gripe(gripe) => gripe.fmt(f),
            Saying::Fault(line) => write!(f, "{FAULT} {line}"),
            Saying::New(line) => write!(f, "{NEW} {line}"),
            Saying::Once(why) => write!(f, "{ONCE} {why}"),
        }
    }
}

/// A text that says nothing of what went wrong.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[error(
    "{0:?} says nothing of what went wrong: `1=N-0001` for a note you wrote on it, `1=fault <what is broken or missing>`, \
     or `1=once <why it was a single case>`, the last two in at least {FEWEST} words"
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
        let words = |opening: &str| {
            let line = said.strip_prefix(opening)?;
            let enough = line.starts_with(char::is_whitespace)
                && line.split_whitespace().count() >= FEWEST;
            enough.then(|| line.trim().to_owned())
        };
        let id = said.parse().map(Saying::Note);
        let saying = id
            .or_else(|_| said.parse().map(Saying::Gripe))
            .ok()
            .or_else(|| words(ONCE).map(Saying::Once))
            .or_else(|| words(FAULT).map(Saying::Fault))
            .or_else(|| words(NEW).map(Saying::New));
        Ok(MetAnswer {
            number,
            saying: saying.ok_or_else(refused)?,
        })
    }
}

impl MetAnswer {
    /// Whether it speaks of the same thing as `other`.
    pub(crate) fn is_of_same(&self, other: &MetAnswer) -> bool {
        self.number == other.number
    }
}

impl fmt::Display for MetAnswer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}={}", self.number, self.saying)
    }
}

/// What went wrong, each with its answer.
#[derive(Clone, Default)]
pub(crate) struct Asked(Vec<(Met, Option<Saying>)>);

impl Asked {
    /// How `answers` stand to what was `met`. Refused where one names a number that is not there, or one twice.
    pub(crate) fn of(met: Vec<Met>, answers: &[MetAnswer]) -> Result<Asked, Refusal> {
        let mut asked: Vec<(Met, Option<Saying>)> =
            met.into_iter().map(|met| (met, None)).collect();
        for MetAnswer { number, saying } in answers {
            let Some((_, answer)) =
                number.checked_sub(1).and_then(|at| asked.get_mut(at))
            else {
                return Err(Refusal::new(format!(
                    "--met {number}: `co` asks about no such number here."
                )));
            };
            if answer.replace(saying.clone()).is_some() {
                return Err(Refusal::new(format!("--met answers twice for {number}.")));
            }
        }
        Ok(Asked(asked))
    }

    fn open(&self) -> impl Iterator<Item = (usize, &Met)> {
        let numbered = (1..).zip(&self.0);
        numbered.filter_map(|(number, (met, saying))| {
            saying.is_none().then_some((number, met))
        })
    }

    /// Whether each has its answer.
    pub(crate) fn answered(&self) -> bool {
        self.open().next().is_none()
    }

    /// What the refused command lacks: a flag for each without an answer.
    pub(crate) fn lacks(&self) -> String {
        let lacks = self.open().map(|(number, _)| {
            format!(" --met \"{number}=<N-…, {FAULT} what, or {ONCE} why>\"")
        });
        lacks.collect()
    }

    /// Each with its number and its answer.
    pub(crate) fn answers(self) -> impl Iterator<Item = (usize, Met, Saying)> {
        let numbered = (1..).zip(self.0);
        numbered.filter_map(|(number, (met, saying))| Some((number, met, saying?)))
    }
}

/// Those without an answer, by number.
impl fmt::Display for Asked {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.open()
            .try_for_each(|(number, met)| write!(f, "\n{number}. {met}"))
    }
}
