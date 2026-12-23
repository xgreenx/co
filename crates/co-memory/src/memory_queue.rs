//! The memory queue: knowledge the store lacks, waiting to become its facts, and the worker that turns it into facts.
//! Each step appends one line to a JSONL file: a memory queued; the facts a Claude model wrote from it, each with the
//! triggers a second model wrote; and the ids the store gave them. A fact's key is its memory's key and its number
//! among the memory's facts, so a store that added it before returns it again. Writing and storing are runs of their
//! own, so the models' work waits for no store; one run holds the queue at a time, under a lock on the file. A run that
//! dies between two steps leaves the next step to the next run, so a written memory is never asked again.

use std::fmt;
use std::fs::{DirBuilder, File, OpenOptions, TryLockError};
use std::io::{self, BufRead, BufReader, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use co_core::Refusal;
use co_core::company::OWNER;
use indexmap::IndexMap;
use jiff::Timestamp;
use regex::{Captures, Regex};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::chat::{ChatError, ClaudeAnswer, ClaudeAsk, ClaudeRun, Model};
use crate::fact::{Cite, FactId, FactKind};
use crate::fact_store::{FactStore, FactStoreError, NewFact};
use crate::intake::{Origin, SourceRef};

/// The queue's file in its folder.
const FILE: &str = "memories.jsonl";
/// What the facts model is asked: the memory graph's extraction job, then the memory's numbered lines.
const FACTS_JOB: &str = include_str!("memory_queue/facts.txt");
/// The facts model's answer.
const FACTS_SCHEMA: &str = include_str!("memory_queue/facts.json");
/// What the triggers model is asked, then one fact's passage.
const TRIGGERS_JOB: &str = include_str!("memory_queue/triggers.txt");
/// The triggers model's answer.
const TRIGGERS_SCHEMA: &str = include_str!("memory_queue/triggers.json");
/// The most triggers a fact keeps.
const TRIGGERS: usize = 10;

/// What a memory's text never carries to a model or the curator, in the order they apply: keys, tokens and passwords,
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

/// Knowledge the store lacks: a file's text, by the file's path.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Memory {
    /// The file's path.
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

impl fmt::Display for MemoryKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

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

    /// Its text with each line prefixed `<n>|`, from 1, as the facts model reads it.
    fn numbered(&self) -> String {
        self.text
            .lines()
            .enumerate()
            .map(|(i, line)| format!("{}|{line}\n", self.skipped + i + 1))
            .collect()
    }

    /// The file's line `n`, from 1, as a cite with the line's text; none outside its text.
    fn cite(&self, n: usize) -> Option<Cite> {
        let line = self.text.lines().nth(n.checked_sub(self.skipped + 1)?)?;
        Some(Cite {
            source: format!("{}:{n}", self.source),
            line: Some(line.to_owned()),
        })
    }
}

/// A fact as the facts model writes it.
#[derive(Debug, Deserialize)]
struct Draft {
    kind: FactKind,
    text: String,
    because: String,
    decision: String,
    about: Vec<String>,
    lines: Vec<usize>,
}

/// The facts model's answer.
#[derive(Debug, Deserialize)]
struct Drafts {
    facts: Vec<Draft>,
}

/// The triggers model's answer.
#[derive(Debug, Deserialize)]
struct Triggers {
    triggers: Vec<String>,
}

impl Draft {
    /// The fact as the store's searches read it: its text, its reason and what it is about.
    fn passage(&self) -> String {
        let mut passage = self.text.clone();
        if !self.because.is_empty() {
            passage.push_str(&format!(" Because: {}", self.because));
        }
        if !self.about.is_empty() {
            passage.push_str(&format!(" About: {}.", self.about.join(", ")));
        }
        passage
    }

    /// The fact citing the lines of `memory` it names, `number` among the memory's facts, with `triggers`; none
    /// when it names none of its lines.
    fn fact(self, memory: &Memory, number: usize, triggers: Vec<String>) -> Option<NewFact> {
        let cites: Vec<Cite> = self.lines.iter().filter_map(|&n| memory.cite(n)).collect();
        if cites.is_empty() {
            return None;
        }
        let some = |text: String| Some(text).filter(|text| !text.is_empty());
        Some(NewFact {
            key: format!("{}/{number}", memory.key()),
            kind: self.kind,
            text: self.text,
            because: some(self.because),
            decision: some(self.decision),
            cites,
            about: self.about,
            situations: Vec::new(),
            triggers,
        })
    }

    /// Whether it cites a line of `memory`.
    fn cites(&self, memory: &Memory) -> bool {
        self.lines.iter().any(|&n| memory.cite(n).is_some())
    }
}

/// A memory's facts and what writing them cost.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Written {
    /// Its facts, in the facts model's order, each with its triggers.
    pub facts: Vec<NewFact>,
    /// Dollars at list prices, both models together.
    pub usd: f64,
}

/// A Claude model's structured output, read as `T`.
trait Structured {
    /// The output as `T`; `what` names it in the error.
    fn read<T: DeserializeOwned>(&self, what: &'static str) -> Result<T, ChatError>;
}

impl Structured for ClaudeAnswer {
    fn read<T: DeserializeOwned>(&self, what: &'static str) -> Result<T, ChatError> {
        let output = self
            .output
            .as_deref()
            .ok_or_else(|| ChatError::Model(format!("no structured output for {what}")))?;
        serde_json::from_str(output).map_err(|source| ChatError::Answer { what, source })
    }
}

/// The models a memory's facts come from: one writes the facts, the other each fact's triggers.
pub struct Writer<'a> {
    /// How a Claude model runs.
    pub claude: &'a dyn ClaudeRun,
    /// The model writing the facts.
    pub facts: Model,
    /// The model writing each fact's triggers.
    pub triggers: Model,
}

impl Writer<'_> {
    /// The facts `memory` holds, each with its triggers; a fact citing none of its lines is left out.
    pub fn write(&self, memory: &Memory) -> Result<Written, ChatError> {
        let text = format!(
            "{}=== {}\n{}",
            FACTS_JOB.replace("{owner}", OWNER),
            memory.source,
            memory.numbered()
        );
        let answer = self.claude.run(&ClaudeAsk {
            model: &self.facts,
            text: &text,
            schema: FACTS_SCHEMA,
        })?;
        let mut written = Written {
            facts: Vec::new(),
            usd: answer.usd,
        };
        let drafts = answer.read::<Drafts>("the facts")?.facts;
        for draft in drafts.into_iter().filter(|draft| draft.cites(memory)) {
            let answer = self.claude.run(&ClaudeAsk {
                model: &self.triggers,
                text: &format!("{TRIGGERS_JOB}{}", draft.passage()),
                schema: TRIGGERS_SCHEMA,
            })?;
            written.usd += answer.usd;
            let triggers = answer
                .read::<Triggers>("the triggers")?
                .triggers
                .into_iter()
                .map(|trigger| trigger.trim().to_owned())
                .filter(|trigger| !trigger.is_empty())
                .take(TRIGGERS)
                .collect();
            let number = written.facts.len();
            written.facts.extend(draft.fact(memory, number, triggers));
        }
        Ok(written)
    }
}

/// One line of the queue's file, told apart by its `step`.
#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "step", rename_all = "lowercase")]
enum Entry {
    /// A memory waiting for its facts, or for the curator's decision when it came with its context.
    Queued {
        /// The memory.
        memory: Memory,
        /// When.
        at: Timestamp,
        /// What it came from, on a candidate for the curator.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        context: Option<Origin>,
    },
    /// A memory's facts, written and not yet stored.
    Written {
        /// The memory.
        key: MemoryKey,
        /// Its facts.
        #[serde(flatten)]
        written: Written,
    },
    /// A memory whose facts the store holds.
    Stored {
        /// The memory.
        key: MemoryKey,
        /// The ids the store gave its facts.
        facts: Vec<FactId>,
    },
    /// A candidate the curator decided, which the curator writes.
    Curated {
        /// The candidate.
        key: MemoryKey,
        /// The commit of the curated store that holds the decision.
        commit: String,
    },
}

/// How far the worker took a memory.
enum Step {
    Queued(Memory),
    Written(Written),
    Stored,
    Curated,
}

/// What one run of the worker did.
#[derive(Debug, Default)]
pub struct Ran {
    /// The memories whose facts it wrote.
    pub written: usize,
    /// The memories whose facts it stored.
    pub stored: usize,
    /// The facts it wrote or stored.
    pub facts: usize,
    /// Dollars the models cost this run.
    pub usd: f64,
    /// The memories a model gave no facts for, each with why; the next run asks again.
    pub failed: Vec<(MemoryKey, ChatError)>,
}

impl fmt::Display for Ran {
    /// `wrote 12 facts of 3 memories, stored 0 memories, for $0.41`, then each failed memory on a line of its own.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "wrote {} facts of {} memories, stored {} memories, for ${:.2}",
            self.facts, self.written, self.stored, self.usd
        )?;
        for (key, error) in &self.failed {
            write!(f, "\n  {key}: {error}")?;
        }
        Ok(())
    }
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
    /// Another worker holds the queue.
    #[error("{}: another worker runs the queue", path.display())]
    Busy {
        /// The file.
        path: PathBuf,
    },
    /// The store refused a fact.
    #[error("{key}: {source}")]
    Store {
        /// The memory.
        key: MemoryKey,
        /// Why.
        source: FactStoreError,
    },
}

impl From<MemoryQueueError> for Refusal {
    fn from(error: MemoryQueueError) -> Refusal {
        Refusal::new(error.to_string())
    }
}

/// The memory queue: one JSONL file, a line per step, in a folder only its owner reads.
pub struct MemoryQueue {
    file: PathBuf,
}

impl MemoryQueue {
    /// The queue kept in `folder`.
    pub fn of(folder: &Path) -> MemoryQueue {
        MemoryQueue {
            file: folder.join(FILE),
        }
    }

    /// The queue kept in the file `file`: the curator's, which `build/memory.toml` names.
    pub fn at(file: PathBuf) -> MemoryQueue {
        MemoryQueue { file }
    }

    /// Queues `memory` unless the queue holds its key; whether it was queued.
    pub fn queue(&self, memory: Memory, at: Timestamp) -> Result<bool, MemoryQueueError> {
        if self.steps()?.contains_key(&memory.key()) {
            return Ok(false);
        }
        self.append(&Entry::Queued {
            memory,
            at,
            context: None,
        })?;
        Ok(true)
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

    /// Writes the facts of each memory queued and not yet written, in the order queued, until the models have cost
    /// `budget` dollars; a memory queued meanwhile, or left by the budget, waits for the next run.
    pub fn write(&self, writer: &Writer<'_>, budget: f64) -> Result<Ran, MemoryQueueError> {
        let held = self.lock()?;
        let mut ran = Ran::default();
        for (key, step) in self.steps()? {
            let Step::Queued(memory) = step else {
                continue;
            };
            if ran.usd >= budget {
                break;
            }
            match writer.write(&memory) {
                Ok(written) => {
                    ran.usd += written.usd;
                    ran.written += 1;
                    ran.facts += written.facts.len();
                    self.append(&Entry::Written { key, written })?;
                }
                Err(error) => ran.failed.push((key, error)),
            }
        }
        drop(held);
        Ok(ran)
    }

    /// Adds the facts of each memory written and not yet stored to `store`, in the order queued.
    pub fn store(&self, store: &mut impl FactStore) -> Result<Ran, MemoryQueueError> {
        let held = self.lock()?;
        let mut ran = Ran::default();
        for (key, step) in self.steps()? {
            let Step::Written(written) = step else {
                continue;
            };
            let mut facts = Vec::with_capacity(written.facts.len());
            for fact in written.facts {
                let fact = store.add(fact).map_err(|source| MemoryQueueError::Store {
                    key: key.clone(),
                    source,
                })?;
                facts.push(fact.id);
            }
            ran.stored += 1;
            ran.facts += facts.len();
            self.append(&Entry::Stored { key, facts })?;
        }
        drop(held);
        Ok(ran)
    }

    /// The queue's file, locked for this worker alone while the returned file stays open.
    fn lock(&self) -> Result<File, MemoryQueueError> {
        let file = self.open()?;
        match file.try_lock() {
            Ok(()) => Ok(file),
            Err(TryLockError::WouldBlock) => Err(MemoryQueueError::Busy {
                path: self.file.clone(),
            }),
            Err(TryLockError::Error(source)) => Err(self.io(source)),
        }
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

    /// Appends `entry` as one line.
    fn append(&self, entry: &Entry) -> Result<(), MemoryQueueError> {
        self.put(&mut self.open()?, entry)
    }

    /// Writes `entry` as one line to `file`, opened to append.
    fn put(&self, file: &mut File, entry: &Entry) -> Result<(), MemoryQueueError> {
        let mut line = serde_json::to_vec(entry).map_err(|source| self.io(io::Error::other(source)))?;
        line.push(b'\n');
        file.write_all(&line).map_err(|source| self.io(source))
    }

    /// Each memory by its key, in the order first queued, with the last step it reached; none while the file is
    /// missing.
    fn steps(&self) -> Result<IndexMap<MemoryKey, Step>, MemoryQueueError> {
        let mut steps = IndexMap::new();
        for entry in self.entries()? {
            match entry {
                Entry::Queued { memory, .. } => {
                    steps.entry(memory.key()).or_insert(Step::Queued(memory));
                }
                Entry::Written { key, written } => {
                    steps.insert(key, Step::Written(written));
                }
                Entry::Stored { key, .. } => {
                    steps.insert(key, Step::Stored);
                }
                Entry::Curated { key, .. } => {
                    steps.insert(key, Step::Curated);
                }
            }
        }
        Ok(steps)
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
