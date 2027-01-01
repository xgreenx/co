//! The line that records a decision.

use co_core::{
    Refusal,
    WordId,
    company::OWNER,
};
use co_store::task::{
    Task,
    TaskFile,
    Tasks,
};
use serde::{
    Deserialize,
    Serialize,
};
use std::{
    fmt,
    num::NonZeroUsize,
    str::FromStr,
};
use thiserror::Error;

use super::{
    CheckError,
    Saying,
    first,
};
use crate::text::Words;

/// The task store's folder, as a source cites a line in it.
const STORE: &str = ".tasks/";

/// The log of the owner's words from the page.
const WORDS: &str = "words.jsonl";

/// The line that quotes a decision's words, `path:line`: a file of the task store, `.tasks/T-0001/intake.md:3`, or a
/// place outside it, cited as given. Its line counts from 1, and only the form co writes reads, no `0` or `07`, so each
/// source writes back as it was read.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Source {
    path: String,
    line: NonZeroUsize,
}

/// A text that is no `file:line`.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[error("--source {0:?} is no file:line")]
pub struct SourceError(String);

impl Source {
    /// Line `number` of the intake of `task`, as a decision cites it: `.tasks/T-0001/intake.md:3`; none for line 0.
    pub fn intake(task: &str, number: usize) -> Option<Source> {
        Some(Source {
            path: format!("{STORE}{task}/{}", TaskFile::Intake.name()),
            line: NonZeroUsize::new(number)?,
        })
    }

    /// The path in the task store of the file it cites, `T-0001/intake.md`; none for a place outside the
    /// store. The gate reads the source in a git tree, so a task folder is cited as task folders are spelt: `t-0001` is
    /// refused.
    pub fn cited(&self) -> Result<Option<&str>, Refusal> {
        let Some(path) = self.path.strip_prefix(STORE) else {
            return Ok(None);
        };
        match self.task() {
            Some(folder) if !Task::is_id(folder) => {
                Err(Refusal::new(format!("{folder} is no task")))
            }
            _ => Ok(Some(path)),
        }
    }

    /// The folder of the task whose file it cites, as it is spelt there; none for any other place.
    pub fn task(&self) -> Option<&str> {
        let path = self.path.strip_prefix(STORE)?;
        let folder = path.split_once('/').map_or(path, |(folder, _)| folder);
        Task::is_id(&folder.to_uppercase()).then_some(folder)
    }

    /// Whether the line it cites in `text`, the cited file's whole text, holds the first line of `words`, compared
    /// folded.
    pub fn quotes(&self, text: &str, words: &str) -> bool {
        let lines: Vec<&str> = text.lines().collect();
        let line = lines.get(self.line.get() - 1).copied().unwrap_or_default();
        line.folded().contains(&first(words).folded())
    }

    /// The owner's whole words on the store line it cites, spelt as `tasks` lists it, where that line quotes him; `words`,
    /// those a decision quotes, where it cites another place or a line that quotes nobody.
    pub fn said(
        &self,
        tasks: &(impl Tasks + ?Sized),
        words: &str,
    ) -> Result<String, Refusal> {
        let Some(cited) = self.cited()? else {
            return Ok(words.to_owned());
        };
        Ok(self.said_in(&Saying::all(&tasks.text_at(cited)?), words))
    }

    /// The same, where `sayings` are those of the file that it cites.
    pub(crate) fn said_in(&self, sayings: &[Saying], words: &str) -> String {
        let mut cited = sayings
            .iter()
            .filter(|saying| saying.number == self.line.get());
        cited
            .next()
            .map_or(words, |saying| &saying.words)
            .to_owned()
    }

    /// Refused unless the store file it cites, spelt as `tasks` lists it, holds the first line of `words` on its line;
    /// a place outside the store is taken as cited.
    pub fn check(
        &self,
        tasks: &(impl Tasks + ?Sized),
        words: &str,
    ) -> Result<(), CheckError> {
        let Some(cited) = self.cited()? else {
            return Ok(());
        };
        if !tasks.listed(cited)? {
            let refusal = format!("{self}: the store holds no file spelt {}", cited);
            return Err(Refusal::new(refusal).into());
        }
        if !self.quotes(&tasks.text_at(cited)?, words) {
            let refusal = format!(
                "{self} does not hold these words; cite the line that quotes {OWNER}"
            );
            return Err(Refusal::new(refusal).into());
        }
        Ok(())
    }
}

impl fmt::Display for Source {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.path, self.line)
    }
}

impl FromStr for Source {
    type Err = SourceError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let error = || SourceError(text.to_owned());
        let (path, number) = text.rsplit_once(':').ok_or_else(error)?;
        let line: NonZeroUsize = number.parse().map_err(|_| error())?;
        match !path.is_empty() && line.to_string() == number {
            true => Ok(Source {
                path: path.to_owned(),
                line,
            }),
            false => Err(error()),
        }
    }
}

impl From<WordId> for Source {
    /// The word's line in the log of the owner's words, which holds one a line, in the order of their numbers.
    fn from(id: WordId) -> Source {
        Source {
            path: WORDS.to_owned(),
            line: NonZeroUsize::MIN.saturating_add(id.number() as usize - 1),
        }
    }
}

co_core::as_text!(Source);
