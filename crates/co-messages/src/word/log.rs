//! The file the owner's words are kept in, one JSON line each, in the order said.

use std::path::{
    Path,
    PathBuf,
};

use co_core::WordId;
use serde::{
    Deserialize,
    Serialize,
};
use thiserror::Error;

use super::Said;
use crate::lines::{
    OwnLines,
    OwnLinesError,
};

/// The version of a line.
const VERSION: u8 = 1;

/// The file's name in its folder.
const FILE: &str = "words.jsonl";

/// A log of words the daemon cannot serve.
#[derive(Debug, Error)]
pub enum LogError {
    /// It could not be read or written.
    #[error(transparent)]
    Io(#[from] OwnLinesError),
    /// A line is no word.
    #[error("{path} line {line}: {source}")]
    Line {
        /// The file.
        path: PathBuf,
        /// Its number, from 1.
        line: usize,
        /// Why.
        source: serde_json::Error,
    },
    /// A line does not carry the number that follows the line before: one was added or taken out by hand.
    #[error("{path} line {line}: the word {found} stands where {expected} belongs")]
    Order {
        /// The file.
        path: PathBuf,
        /// Its number, from 1.
        line: usize,
        /// The number it carries.
        found: WordId,
        /// The one that belongs there.
        expected: WordId,
    },
    /// The file is not as long as the daemon left it.
    #[error(
        "{path}: {found} bytes where the daemon wrote {wrote}; it was changed outside the daemon"
    )]
    Length {
        /// The file.
        path: PathBuf,
        /// How many the daemon wrote.
        wrote: u64,
        /// How many it holds.
        found: u64,
    },
}

/// A word's line: the format's version, then the word.
#[derive(Serialize, Deserialize)]
struct Line<S> {
    v: u8,
    #[serde(flatten)]
    said: S,
}

/// The file, open to append, and every word in it.
#[derive(Debug)]
pub(crate) struct Log {
    lines: OwnLines,
    said: Vec<Said>,
}

impl Log {
    /// The log in `folder`, new where there is none. The page sends the form of a word that was cut off again.
    pub(crate) fn open(folder: &Path) -> Result<Log, LogError> {
        let (lines, text) = OwnLines::open(folder, FILE)?;
        let mut said = Vec::<Said>::new();
        for (line, text) in (1..).zip(text.split_inclusive(|byte| *byte == b'\n')) {
            let path = || lines.path().to_owned();
            let word: Line<Said> =
                serde_json::from_slice(text).map_err(|source| LogError::Line {
                    path: path(),
                    line,
                    source,
                })?;
            let expected = Log::after(said.last());
            if word.said.id != expected {
                return Err(LogError::Order {
                    path: path(),
                    line,
                    found: word.said.id,
                    expected,
                });
            }
            said.push(word.said);
        }
        Ok(Log { lines, said })
    }

    /// Every word, in the order said.
    pub(crate) fn said(&self) -> &[Said] {
        &self.said
    }

    /// The number the next word gets.
    pub(crate) fn next(&self) -> WordId {
        Log::after(self.said.last())
    }

    /// The number after `last`'s.
    fn after(last: Option<&Said>) -> WordId {
        last.map_or(WordId::after(0), |last| last.id.next())
    }

    /// Writes `said` as the last line, on disk before it returns. A file of another length than it was left at takes
    /// none, also one that kept part of a failed write.
    pub(crate) fn add(&mut self, said: Said) -> Result<(), LogError> {
        let (wrote, found) = (self.lines.end(), self.lines.on_disk()?);
        if found != wrote {
            return Err(LogError::Length {
                path: self.lines.path().to_owned(),
                wrote,
                found,
            });
        }
        self.lines.add(&Line {
            v: VERSION,
            said: &said,
        })?;
        self.said.push(said);
        Ok(())
    }
}
