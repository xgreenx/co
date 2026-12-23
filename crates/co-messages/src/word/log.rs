//! The file the owner's words are kept in, one JSON line each, in the order said.

use std::fs::{DirBuilder, File, OpenOptions};
use std::io::{self, BufRead, BufReader, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use co_core::WordId;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use super::Said;

/// The version of a line.
const VERSION: u8 = 1;

/// The file's name in its folder.
const FILE: &str = "words.jsonl";

/// A log of words the daemon cannot serve.
#[derive(Debug, Error)]
pub enum LogError {
    /// It could not be read or written.
    #[error("{path}: {source}")]
    Io {
        /// The file.
        path: PathBuf,
        /// Why.
        source: io::Error,
    },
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
    #[error("{path}: {found} bytes where the daemon wrote {wrote}; it was changed outside the daemon")]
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
pub(super) struct Log {
    path: PathBuf,
    file: File,
    /// How long the file is.
    end: u64,
    said: Vec<Said>,
}

impl Log {
    /// The log in `folder`, new where there is none. A last line without its end, which the daemon was writing when it
    /// stopped and never answered, is cut off: the page sends its form again.
    pub(super) fn open(folder: &Path) -> Result<Log, LogError> {
        let path = folder.join(FILE);
        let io = |source| LogError::Io {
            path: path.clone(),
            source,
        };
        DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(folder)
            .map_err(io)?;
        let file = OpenOptions::new()
            .read(true)
            .append(true)
            .create(true)
            .mode(0o600)
            .open(&path)
            .map_err(io)?;
        let mut reader = BufReader::new(&file);
        let (mut said, mut end, mut line) = (Vec::<Said>::new(), 0, Vec::new());
        loop {
            line.clear();
            let read = reader.read_until(b'\n', &mut line).map_err(io)?;
            if read == 0 {
                break;
            }
            if !line.ends_with(b"\n") {
                tracing::warn!(path = %path.display(), bytes = read, "a word cut short as the daemon stopped is dropped");
                file.set_len(end).map_err(io)?;
                break;
            }
            let number = said.len() + 1;
            let word: Line<Said> = serde_json::from_slice(&line).map_err(|source| LogError::Line {
                path: path.clone(),
                line: number,
                source,
            })?;
            let expected = Log::after(said.last());
            if word.said.id != expected {
                return Err(LogError::Order {
                    path: path.clone(),
                    line: number,
                    found: word.said.id,
                    expected,
                });
            }
            said.push(word.said);
            end += read as u64;
        }
        Ok(Log { path, file, end, said })
    }

    /// Every word, in the order said.
    pub(super) fn said(&self) -> &[Said] {
        &self.said
    }

    /// The number the next word gets.
    pub(super) fn next(&self) -> WordId {
        Log::after(self.said.last())
    }

    /// The number after `last`'s.
    fn after(last: Option<&Said>) -> WordId {
        last.map_or(WordId::after(0), |last| last.id.next())
    }

    /// Writes `said` as the last line, on disk before it returns. A write that fails is cut off again.
    pub(super) fn add(&mut self, said: Said) -> Result<(), LogError> {
        let mut line = serde_json::to_vec(&Line {
            v: VERSION,
            said: &said,
        })
        .map_err(|source| LogError::Line {
            path: self.path.clone(),
            line: self.said.len() + 1,
            source,
        })?;
        line.push(b'\n');
        let found = self.file.metadata().map_err(|e| self.error(e))?.len();
        if found != self.end {
            return Err(LogError::Length {
                path: self.path.clone(),
                wrote: self.end,
                found,
            });
        }
        if let Err(source) = self.file.write_all(&line).and_then(|()| self.file.sync_all()) {
            // A cut that fails leaves the file longer than `end`, which the next word refuses.
            if let Err(error) = self.file.set_len(self.end) {
                tracing::warn!(path = %self.path.display(), %error, "a failed write could not be cut off");
            }
            return Err(self.error(source));
        }
        self.end += line.len() as u64;
        self.said.push(said);
        Ok(())
    }

    fn error(&self, source: io::Error) -> LogError {
        LogError::Io {
            path: self.path.clone(),
            source,
        }
    }
}
