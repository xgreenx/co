//! One log the tally reads: its kind by where it lies, how far it is read, and what its reads added.

use std::{
    borrow::Cow,
    fs,
    path::{
        Path,
        PathBuf,
    },
};

use jiff::Timestamp;
use serde::{
    Deserialize,
    Serialize,
};

use crate::{
    job::JobSpend,
    json::object,
    lines::Reader,
    mail::MessageNumber,
    prices::Prices,
    refs::Words,
    spend::Spend,
    transcript::{
        AgentMeta,
        AgentRead,
        SessionGrowth,
        SessionRead,
    },
    turn::ClosedTurn,
    wire::WireRead,
};

/// How far a log is read, and what its reader keeps for the lines after: a session's last turn and its sends awaiting
/// output, a subagent's totals, a Kimi Code log's last turn; a launcher's records and the jobs' keep nothing.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Cursor {
    /// A Claude Code session's transcript.
    Session {
        /// The offset after the last whole line read.
        offset: u64,
        /// The reader's state.
        read: SessionRead,
    },
    /// A subagent's transcript.
    Agent {
        /// The offset after the last whole line read.
        offset: u64,
        /// Its totals so far.
        read: Box<AgentRead>,
    },
    /// A Kimi Code agent's `wire.jsonl`.
    Wire {
        /// The offset after the last whole line read.
        offset: u64,
        /// The reader's state.
        read: WireRead,
    },
    /// A launcher's `usage.jsonl`.
    Spends {
        /// The offset after the last whole line read.
        offset: u64,
    },
    /// A session's `co agent` jobs.
    Jobs {
        /// The offset after the last whole line read.
        offset: u64,
    },
}

/// What a read added that no later line changes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Entry {
    /// A closed turn.
    Turn(ClosedTurn),
    /// Messages a session's own `co msg send` reported sending.
    Sent(Vec<MessageNumber>),
    /// Messages a session read: those its `co msg read` marked and those carried to it whole.
    Read(Vec<MessageNumber>),
    /// A turn a launcher recorded.
    Spend(Spend),
    /// A `co agent` job.
    Job(JobSpend),
}

/// One read of a piece of a log: where it reached, what it added, and whether it reached the log's end.
#[derive(Debug)]
pub struct Grown {
    /// The reader's state after it.
    pub cursor: Cursor,
    /// What it added.
    pub entries: Vec<Entry>,
    /// It reached the end the log had when the read began, or a line still being written.
    pub done: bool,
}

/// The bytes of a log read in one piece: more than its longest line.
pub const PIECE: u64 = 64 * 1024 * 1024;

/// What a log is read with.
#[derive(Debug)]
pub struct LogReader<'r> {
    /// What holds the bytes of a piece.
    pub reader: &'r mut Reader,
    /// The bytes that one read takes, such as [`PIECE`].
    pub piece: u64,
    /// What the tokens cost.
    pub prices: &'r Prices,
    /// The launchers' folder: a log of Kimi Code lies below it, and is reached through no link there.
    pub launchers: &'r Path,
}

impl Cursor {
    /// A new log's cursor for a log of `kind`.
    pub fn of(kind: Kind) -> Cursor {
        match kind {
            Kind::Session => Cursor::Session {
                offset: 0,
                read: SessionRead::default(),
            },
            Kind::Agent => Cursor::Agent {
                offset: 0,
                read: Box::default(),
            },
            Kind::Wire => Cursor::Wire {
                offset: 0,
                read: WireRead::default(),
            },
            Kind::Spends => Cursor::Spends { offset: 0 },
            Kind::Jobs => Cursor::Jobs { offset: 0 },
        }
    }

    /// The offset after the last whole line read.
    pub fn offset(&self) -> u64 {
        match self {
            Cursor::Session { offset, .. }
            | Cursor::Agent { offset, .. }
            | Cursor::Wire { offset, .. }
            | Cursor::Spends { offset }
            | Cursor::Jobs { offset } => *offset,
        }
    }

    /// The kind of log it reads.
    pub fn kind(&self) -> Kind {
        match self {
            Cursor::Session { .. } => Kind::Session,
            Cursor::Agent { .. } => Kind::Agent,
            Cursor::Wire { .. } => Kind::Wire,
            Cursor::Spends { .. } => Kind::Spends,
            Cursor::Jobs { .. } => Kind::Jobs,
        }
    }

    /// Reads the piece of `path` past it with `by`, up to the line that the piece ends inside (a Kimi Code log skips a line
    /// longer than a piece), of a log `size` bytes long. A subagent's meta is read again once its transcript is read to
    /// its end.
    pub fn grow(&self, path: &Path, size: u64, by: LogReader<'_>) -> Grown {
        let LogReader {
            reader,
            piece,
            prices,
            launchers,
        } = by;
        let whole = self.kind() != Kind::Wire;
        let read = match self.kind() {
            Kind::Wire => {
                reader.read_below(launchers, path, (self.offset(), piece, whole))
            }
            _ => reader.read(path, self.offset(), piece, whole),
        };
        let done = read.end >= size || read.end == self.offset();
        let mut cursor = self.clone();
        let mut entries = Vec::new();
        match &mut cursor {
            Cursor::Session {
                offset,
                read: state,
            } => {
                let mut grown = SessionGrowth::default();
                for line in read.each() {
                    state.take(line, prices, &mut grown);
                }
                entries.extend(grown.closed.into_iter().map(Entry::Turn));
                if !grown.sent.is_empty() {
                    entries.push(Entry::Sent(grown.sent));
                }
                if !grown.read.is_empty() {
                    entries.push(Entry::Read(grown.read));
                }
                *offset = read.end;
            }
            Cursor::Agent {
                offset,
                read: state,
            } => {
                for line in read.each() {
                    state.take(line, prices);
                }
                *offset = read.end;
                if done {
                    state.meta = AgentMeta::of(
                        &fs::read(AgentFiles::of_transcript(path).meta)
                            .unwrap_or_default(),
                    );
                }
            }
            Cursor::Wire {
                offset,
                read: state,
            } => {
                let mut closed = Vec::new();
                for line in read.each() {
                    state.take(line, prices, &mut closed);
                }
                entries.extend(closed.into_iter().map(Entry::Turn));
                *offset = read.end;
            }
            Cursor::Spends { offset } => {
                entries.extend(
                    read.each()
                        .filter_map(|line| Spend::of(line, prices))
                        .map(Entry::Spend),
                );
                *offset = read.end;
            }
            Cursor::Jobs { offset } => {
                entries.extend(read.each().filter_map(object).map(Entry::Job));
                *offset = read.end;
            }
        }
        Grown {
            cursor,
            entries,
            done,
        }
    }
}

/// A subagent's two files side by side: its transcript `<id>.jsonl` and its `<id>.meta.json`.
#[derive(Debug)]
pub struct AgentFiles {
    /// Its transcript.
    pub transcript: PathBuf,
    /// Its meta file.
    pub meta: PathBuf,
}

impl AgentFiles {
    /// The files of the subagent whose transcript is `transcript`.
    pub fn of_transcript(transcript: &Path) -> AgentFiles {
        AgentFiles::named(transcript, ".jsonl")
    }

    /// The files of the subagent whose meta file is `meta`.
    pub fn of_meta(meta: &Path) -> AgentFiles {
        AgentFiles::named(meta, ".meta.json")
    }

    /// The files beside `file`, whose name is the subagent's id and `suffix`.
    fn named(file: &Path, suffix: &str) -> AgentFiles {
        let id = file
            .file_name()
            .and_then(|name| name.to_str())
            .and_then(|name| name.strip_suffix(suffix))
            .unwrap_or_default();
        AgentFiles {
            transcript: file.with_file_name(format!("{id}.jsonl")),
            meta: file.with_file_name(format!("{id}.meta.json")),
        }
    }
}

/// The kind of a log.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A Claude Code session's transcript.
    Session,
    /// A subagent's transcript.
    Agent,
    /// A Kimi Code agent's `wire.jsonl`.
    Wire,
    /// A launcher's `usage.jsonl`.
    Spends,
    /// A session's `co agent` jobs.
    Jobs,
}

/// A log as the tally holds it: how far it is read, and what its reads added.
#[derive(Clone, Debug)]
pub struct Log {
    /// How far it is read.
    pub cursor: Cursor,
    /// The inode of the file that was read, where a look found it: another file under the same path is another log.
    pub file: Option<u64>,
    /// Its closed turns.
    pub turns: Vec<ClosedTurn>,
    /// The messages its own sends reported.
    pub sent: Vec<MessageNumber>,
    /// The messages it read, by its own mark or carried to it.
    pub read: Vec<MessageNumber>,
    /// The turns a launcher recorded.
    pub spends: Vec<Spend>,
    /// The `co agent` jobs.
    pub jobs: Vec<JobSpend>,
    /// When it last changed, as the last look found it; none where the system keeps no time.
    pub changed: Option<Timestamp>,
}

impl Log {
    /// A log not read yet.
    pub fn new(kind: Kind) -> Log {
        Log {
            cursor: Cursor::of(kind),
            file: None,
            turns: Vec::new(),
            sent: Vec::new(),
            read: Vec::new(),
            spends: Vec::new(),
            jobs: Vec::new(),
            changed: None,
        }
    }

    /// Adds what a read added, the refs its turns name held in `words`.
    pub fn add(&mut self, entries: &[Entry], words: &mut Words) {
        for entry in entries {
            match entry {
                Entry::Turn(turn) => {
                    let mut turn = turn.clone();
                    turn.share(words);
                    self.turns.push(turn);
                }
                Entry::Sent(sent) => self.sent.extend(sent),
                Entry::Read(read) => self.read.extend(read),
                Entry::Spend(spend) => self.spends.push(spend.clone()),
                Entry::Job(job) => self.jobs.push(job.clone()),
            }
        }
    }

    /// Gives back the room its lists hold past their ends: most logs never grow again.
    pub fn trim(&mut self) {
        self.turns.shrink_to_fit();
        self.sent.shrink_to_fit();
        self.read.shrink_to_fit();
        self.spends.shrink_to_fit();
        self.jobs.shrink_to_fit();
        let open = match &mut self.cursor {
            Cursor::Session { read, .. } => read.open.as_mut(),
            Cursor::Wire { read, .. } => read.open.as_mut(),
            Cursor::Agent { read, .. } => Some(&mut read.turn),
            Cursor::Spends { .. } | Cursor::Jobs { .. } => None,
        };
        if let Some(turn) = open {
            turn.trim();
        }
    }

    /// Its turns: the closed, then the open one as if it closed now.
    pub fn every_turn(&self) -> impl Iterator<Item = Cow<'_, ClosedTurn>> {
        let open = match &self.cursor {
            Cursor::Session { read, .. } => read.open.as_ref(),
            Cursor::Wire { read, .. } => read.open.as_ref(),
            Cursor::Agent { .. } | Cursor::Spends { .. } | Cursor::Jobs { .. } => None,
        };
        let open = open.map(|turn| Cow::Owned(ClosedTurn::from(turn)));
        self.turns.iter().map(Cow::Borrowed).chain(open)
    }
}
