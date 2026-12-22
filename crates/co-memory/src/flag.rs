//! A flag on a memory that is wrong or out of date, and the queue of flagged memories that one worker settles: each
//! flag is one line appended to a JSONL file, and the flags on the same memory make one item. The worker closes a flag
//! with a line of its own, naming the memory and the flag's time, and a closed flag leaves the queue.

use std::collections::HashSet;
use std::fmt;
use std::fs::{DirBuilder, File, OpenOptions};
use std::io::{self, BufRead, BufReader, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::str::FromStr;

use co_core::Refusal;
use indexmap::IndexMap;
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::fact::FactId;

/// The queue's file in its folder.
const FILE: &str = "flags.jsonl";

/// The memory a flag names.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Flagged {
    /// A fact of the memory graph, by the id its line shows.
    Fact(FactId),
    /// A memory read anywhere else, by its words.
    Text(String),
}

impl fmt::Display for Flagged {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Flagged::Fact(id) => write!(f, "{id}"),
            Flagged::Text(words) => write!(f, "{words:?}"),
        }
    }
}

/// Why a memory was flagged: one line of text.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Reason(String);

/// A reason that is empty or runs over more than one line.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("a reason is one line of text: {0:?}")]
pub struct ReasonError(String);

impl FromStr for Reason {
    type Err = ReasonError;

    fn from_str(text: &str) -> Result<Reason, ReasonError> {
        if text.trim().is_empty() || text.contains(['\n', '\r']) {
            Err(ReasonError(text.to_owned()))
        } else {
            Ok(Reason(text.to_owned()))
        }
    }
}

impl TryFrom<String> for Reason {
    type Error = ReasonError;

    fn try_from(text: String) -> Result<Reason, ReasonError> {
        text.parse()
    }
}

impl From<Reason> for String {
    fn from(reason: Reason) -> String {
        reason.0
    }
}

impl fmt::Display for Reason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Who raised a flag, when and why.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Raised {
    /// The member, by the name the company's directory gives it, or the session id of a caller that is no member.
    pub by: String,
    /// When.
    pub at: Timestamp,
    /// Why.
    pub reason: Reason,
}

impl fmt::Display for Raised {
    /// `<member> at <time>: <reason>`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} at {}: {}", self.by, self.at, self.reason)
    }
}

/// One flag: the memory it names and how it was raised.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Flag {
    /// The memory.
    pub memory: Flagged,
    /// Who raised it, when and why.
    #[serde(flatten)]
    pub raised: Raised,
}

/// What the worker did about a flagged memory.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Outcome {
    /// Its text was rewritten under the same id.
    Rewrite,
    /// It was retired.
    Retire,
    /// It was left as it was.
    Keep,
}

/// A flag the worker closed: which flag, who closed it and when, what was done and why, and the store's commit after.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Closed {
    /// The flagged memory.
    pub memory: Flagged,
    /// The closed flag's time, which tells it from the memory's other flags.
    pub flag_at: Timestamp,
    /// Who closed it.
    pub by: String,
    /// When.
    pub at: Timestamp,
    /// What was done.
    pub outcome: Outcome,
    /// Why.
    pub reason: Reason,
    /// The store's commit after it.
    pub commit: String,
}

/// One line of the queue's file, told apart by its `kind`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Entry {
    /// A memory flagged wrong or out of date.
    Flagged(Flag),
    /// A flag closed.
    Closed(Closed),
}

/// A flagged memory and its flags, oldest first: one item of the queue.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    /// The memory.
    pub memory: Flagged,
    /// Each flag on it.
    pub raised: Vec<Raised>,
}

impl fmt::Display for Item {
    /// The memory and how many flags it has, then each flag on a line of its own.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.raised.len() {
            1 => write!(f, "{}, 1 flag:", self.memory)?,
            n => write!(f, "{}, {n} flags:", self.memory)?,
        }
        for raised in &self.raised {
            write!(f, "\n  {raised}")?;
        }
        Ok(())
    }
}

/// The queue's file did not read or write.
#[derive(Debug, thiserror::Error)]
pub enum FlagError {
    /// The file or its folder.
    #[error("{}: {source}", path.display())]
    Io {
        /// The file or folder.
        path: PathBuf,
        /// Why.
        source: io::Error,
    },
    /// A line that is no entry of the queue.
    #[error("{}:{number}: no queue entry: {source}", path.display())]
    Line {
        /// The file.
        path: PathBuf,
        /// The line's number, from 1.
        number: usize,
        /// Why.
        source: serde_json::Error,
    },
}

impl From<FlagError> for Refusal {
    fn from(error: FlagError) -> Refusal {
        Refusal::new(error.to_string())
    }
}

/// The queue of flagged memories: one JSONL file, a line per flag, in a folder only its owner reads.
pub struct FlagQueue {
    file: PathBuf,
}

impl FlagQueue {
    /// The queue kept in `folder`.
    pub fn of(folder: &Path) -> FlagQueue {
        FlagQueue {
            file: folder.join(FILE),
        }
    }

    /// Appends `flag` as one line, making the folder (mode 700) and the file (mode 600) when they are missing; the
    /// item the flag joined, or began.
    pub fn flag(&self, flag: &Flag) -> Result<Item, FlagError> {
        let io = |path: &Path| {
            let path = path.to_owned();
            move |source| FlagError::Io { path, source }
        };
        let folder = self.file.parent().unwrap_or(Path::new("."));
        DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(folder)
            .map_err(io(folder))?;
        let mut line = serde_json::to_vec(&Entry::Flagged(flag.clone()))
            .map_err(io::Error::other)
            .map_err(io(&self.file))?;
        line.push(b'\n');
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .mode(0o600)
            .open(&self.file)
            .map_err(io(&self.file))?;
        file.write_all(&line).map_err(io(&self.file))?;
        drop(file);
        let joined = self.items()?.into_iter().find(|item| item.memory == flag.memory);
        Ok(joined.unwrap_or_else(|| Item {
            memory: flag.memory.clone(),
            raised: vec![flag.raised.clone()],
        }))
    }

    /// The queue's open items: each memory with the flags no closing line names, in the order each was first flagged;
    /// none while the file is missing.
    pub fn items(&self) -> Result<Vec<Item>, FlagError> {
        let file = match File::open(&self.file) {
            Ok(file) => file,
            Err(source) if source.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(source) => {
                return Err(FlagError::Io {
                    path: self.file.clone(),
                    source,
                });
            }
        };
        let mut items: IndexMap<Flagged, Vec<Raised>> = IndexMap::new();
        let mut closed = HashSet::new();
        for (n, line) in BufReader::new(file).lines().enumerate() {
            let line = line.map_err(|source| FlagError::Io {
                path: self.file.clone(),
                source,
            })?;
            if line.trim().is_empty() {
                continue;
            }
            let entry = serde_json::from_str(&line).map_err(|source| FlagError::Line {
                path: self.file.clone(),
                number: n + 1,
                source,
            })?;
            match entry {
                Entry::Flagged(flag) => items.entry(flag.memory).or_default().push(flag.raised),
                Entry::Closed(done) => {
                    closed.insert((done.memory, done.flag_at));
                }
            }
        }
        Ok(items
            .into_iter()
            .filter_map(|(memory, mut raised)| {
                raised.retain(|flag| !closed.contains(&(memory.clone(), flag.at)));
                (!raised.is_empty()).then_some(Item { memory, raised })
            })
            .collect())
    }
}
