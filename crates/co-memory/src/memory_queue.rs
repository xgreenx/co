//! The curator's queue: a JSONL file that gains a line per candidate a member's tool sends and per decision the curator
//! takes.

use std::fs::{DirBuilder, File, OpenOptions};
use std::io::{self, BufRead, BufReader, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use co_core::Refusal;
use jiff::Timestamp;
use regex::{Captures, Regex};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::intake::{Origin, SourceRef};

/// What a memory's text never carries to the curator, in the order they apply: keys, tokens and passwords,
/// and session ids.
static MASKS: LazyLock<[Mask; 5]> = LazyLock::new(|| {
    [
        Mask::new(
            r"(?s)-----BEGIN [A-Z ]*KEY-----.*?-----END [A-Z ]*KEY-----",
            "<secret>",
            Keep::Never,
        ),
        Mask::new(
            r"\b(?:sk-ant-[\w-]+|gh[opusr]_\w+|github_pat_\w+|AKIA[0-9A-Z]{16}|xox[a-z]-[\w-]+)",
            "<secret>",
            Keep::Never,
        ),
        Mask::new(r"\bBearer\s+[\w.~+/=-]+", "Bearer <secret>", Keep::Never),
        // Before a URL's host: a login and its password, or a token alone.
        Mask::new(
            r#"\b[A-Za-z][A-Za-z0-9+.-]{0,30}://(?:[^\s/@:"'`]*:[^\s/"'`,<>*$][^\s/"'`,<>]{3,}@|(?P<login>[\w.~%+-]{20,})@)"#,
            "<secret>",
            Keep::Named,
        ),
        Mask::new(
            r"[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12}",
            "<session>",
            Keep::InHex,
        ),
    ]
});

/// One of [`MASKS`]: a pattern, what stands in for a match, and which matches stay.
struct Mask {
    pattern: Regex,
    stand_in: &'static str,
    keep: Keep,
}

/// Which matches of a mask stay as they are: a look-around, which the `regex` crate lacks.
#[derive(Clone, Copy)]
enum Keep {
    /// Every match is masked.
    Never,
    /// A `login` with no digit stays: a database user's long name, where a token holds one.
    Named,
    /// A uuid inside a longer run of hex characters stays.
    InHex,
}

impl Mask {
    #[expect(clippy::expect_used, reason = "only the masks of this file come here")]
    fn new(pattern: &str, stand_in: &'static str, keep: Keep) -> Mask {
        Mask {
            pattern: Regex::new(pattern).expect("a valid pattern"),
            stand_in,
            keep,
        }
    }

    /// `text` with each match it does not keep masked.
    fn apply(&self, text: &str) -> String {
        self.pattern
            .replace_all(text, |found: &Captures<'_>| {
                let whole = found.get_match();
                if self.keep.keeps(text, found) {
                    whole.as_str().to_owned()
                } else {
                    self.stand_in.to_owned()
                }
            })
            .into_owned()
    }
}

impl Keep {
    /// Whether the match `found` in `text` stays.
    fn keeps(self, text: &str, found: &Captures<'_>) -> bool {
        let whole = found.get_match();
        let before = text[..whole.start()].chars().next_back();
        let after = text[whole.end()..].chars().next();
        match self {
            Keep::Never => false,
            Keep::Named => {
                let login = found.name("login");
                login.is_some_and(|login| !login.as_str().contains(|c: char| c.is_ascii_digit()))
            }
            Keep::InHex => {
                before.is_some_and(|c| c.is_ascii_hexdigit()) || after.is_some_and(|c| c.is_ascii_hexdigit())
            }
        }
    }
}

/// A candidate's text, by its source.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Memory {
    /// Where it comes from: a file's path, or its sender and second.
    pub source: String,
    /// The lines of the file before its text.
    pub skipped: usize,
    /// Its text.
    pub text: String,
}

/// A memory's key: its source and its text's sha256, so a file edited since it was written queues again.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct MemoryKey(String);

impl Memory {
    /// The memory a file at `source` holds: its text after a leading `---` frontmatter block, which names the
    /// session that wrote it, with every key, token, password in a URL and session id masked.
    pub fn of(source: String, file: &str) -> Memory {
        let lines: Vec<&str> = file.split_inclusive('\n').collect();
        let closing = (lines.first().map(|line| line.trim_end()) == Some("---"))
            .then(|| lines.iter().skip(1).position(|line| line.trim_end() == "---"))
            .flatten();
        let skipped = closing.map_or(0, |at| at + 2);
        let text = MASKS
            .iter()
            .fold(lines[skipped..].concat(), |text, mask| mask.apply(&text));
        Memory { source, skipped, text }
    }

    /// Its key.
    pub fn key(&self) -> MemoryKey {
        MemoryKey(format!("{}#{}", self.source, hex::encode(Sha256::digest(&self.text))))
    }
}

/// One line of the queue's file, told apart by its `step`.
#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "step", rename_all = "lowercase")]
enum Entry {
    /// A candidate waiting for the curator's decision.
    Queued {
        /// The memory.
        memory: Memory,
        /// When.
        at: Timestamp,
        /// What it came from, on a candidate for the curator.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        context: Option<Origin>,
    },
    /// A candidate the curator decided, which the curator writes.
    Curated {
        /// The candidate.
        key: MemoryKey,
        /// The commit of the curated store that holds the decision.
        commit: String,
    },
}

/// The queue did not read or write.
#[derive(Debug, thiserror::Error)]
pub enum MemoryQueueError {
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

impl From<MemoryQueueError> for Refusal {
    fn from(error: MemoryQueueError) -> Refusal {
        Refusal::new(error.to_string())
    }
}

/// The curator's queue: one JSONL file, a line per step, in a folder only its owner reads.
pub struct MemoryQueue {
    file: PathBuf,
}

impl MemoryQueue {
    /// The queue kept in the file `file`: the curator's, which `build/memory.toml` names.
    pub fn at(file: PathBuf) -> MemoryQueue {
        MemoryQueue { file }
    }

    /// Queues `memory` for the curator with its `context`, unless it is the text last queued of its source; whether it
    /// was queued. A memory whose source the curator reads, a [`SourceRef`], revises the text last queued of it, so a
    /// text restored after an edit queues again; a proposal or flag, named by its sender and second, is a candidate of
    /// its own and revises nothing, even beside another the same sender sent that second. The read and the append
    /// hold the file's lock, which a curator takes to read the queue and to append its decisions, so no line is read
    /// half written and two senders never queue one text twice; the lock waits for a curator's read, never for its
    /// run.
    pub fn propose(&self, memory: Memory, mut context: Origin, at: Timestamp) -> Result<bool, MemoryQueueError> {
        let mut file = self.open()?;
        file.lock().map_err(|source| self.io(source))?;
        let last = self.entries()?.into_iter().rev().find_map(|entry| match entry {
            Entry::Queued { memory: queued, .. } if queued.source == memory.source => Some(queued.key()),
            _ => None,
        });
        if last.as_ref() == Some(&memory.key()) {
            return Ok(false);
        }
        context.revises = last.filter(|_| memory.source.parse::<SourceRef>().is_ok());
        let entry = Entry::Queued {
            memory,
            at: Timestamp::from_second(at.as_second()).unwrap_or(at),
            context: Some(context),
        };
        self.put(&mut file, &entry)?;
        Ok(true)
    }

    /// The file opened to append, its folder (mode 700) and itself (mode 600) made when missing.
    fn open(&self) -> Result<File, MemoryQueueError> {
        let folder = self.file.parent().unwrap_or(Path::new("."));
        DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(folder)
            .map_err(|source| MemoryQueueError::Io {
                path: folder.to_owned(),
                source,
            })?;
        OpenOptions::new()
            .create(true)
            .append(true)
            .mode(0o600)
            .open(&self.file)
            .map_err(|source| self.io(source))
    }

    /// Writes `entry` as one line to `file`, opened to append.
    fn put(&self, file: &mut File, entry: &Entry) -> Result<(), MemoryQueueError> {
        let mut line = serde_json::to_vec(entry).map_err(|source| self.io(io::Error::other(source)))?;
        line.push(b'\n');
        file.write_all(&line).map_err(|source| self.io(source))
    }

    /// The file's entries in the order written; none while it is missing.
    fn entries(&self) -> Result<Vec<Entry>, MemoryQueueError> {
        let file = match File::open(&self.file) {
            Ok(file) => file,
            Err(source) if source.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(source) => return Err(self.io(source)),
        };
        let mut entries = Vec::new();
        for (n, line) in BufReader::new(file).lines().enumerate() {
            let line = line.map_err(|source| self.io(source))?;
            if line.trim().is_empty() {
                continue;
            }
            entries.push(serde_json::from_str(&line).map_err(|source| MemoryQueueError::Line {
                path: self.file.clone(),
                number: n + 1,
                source,
            })?);
        }
        Ok(entries)
    }

    /// An error of the queue's file.
    fn io(&self, source: io::Error) -> MemoryQueueError {
        MemoryQueueError::Io {
            path: self.file.clone(),
            source,
        }
    }
}
