//! The curator's intake: a candidate for the memory store with what it came from. A memory file, a row of a
//! task's lessons, one of the owner's decisions, a flagged memory or a member's proposal reaches the curator's queue as
//! a queued [`Memory`](crate::Memory) with its [`Origin`]: its kind, the task and turn it came from, who sent it, when
//! its source said it, the sources it rests on, and the earlier text of the same source it revises.

use std::fmt;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};
use std::str::FromStr;

use co_core::Refusal;
use jiff::Timestamp;
use jiff::civil::{Date, DateTime, Time};
use jiff::tz::TimeZone;
use serde::{Deserialize, Serialize};

use crate::fact::FactId;
use crate::memory_queue::{MemoryKey, MemoryQueue};
use crate::scope::FactLevel;

/// What a candidate is, as the queue's line names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OriginKind {
    /// A fact a member proposes.
    Knowledge,
    /// A member's memory file.
    Memory,
    /// A row of a task's lessons.
    Lesson,
    /// One of the owner's decisions.
    Decision,
    /// A memory a member flagged as wrong or out of date.
    Flag,
}

/// Each kind by the word that names it.
const KINDS: [(OriginKind, &str); 5] = [
    (OriginKind::Knowledge, "knowledge"),
    (OriginKind::Memory, "memory"),
    (OriginKind::Lesson, "lesson"),
    (OriginKind::Decision, "decision"),
    (OriginKind::Flag, "flag"),
];

/// A word that names no kind.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{0:?} is no kind: knowledge, memory, lesson, decision or flag")]
pub struct OriginKindError(String);

impl FromStr for OriginKind {
    type Err = OriginKindError;

    fn from_str(word: &str) -> Result<OriginKind, OriginKindError> {
        KINDS
            .iter()
            .find(|(_, name)| *name == word)
            .map(|(kind, _)| *kind)
            .ok_or_else(|| OriginKindError(word.to_owned()))
    }
}

impl fmt::Display for OriginKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = KINDS.iter().find(|(kind, _)| kind == self).map_or("", |(_, name)| name);
        f.write_str(name)
    }
}

/// When a candidate's source said it, in UTC to the second, written as RFC 3339 with `Z`. A source that gives only its
/// day or its minute is taken at that day's or minute's last second, the latest it could have said it: right for a
/// floor, which counts a fact no earlier than its source could have said it, while a view as of that time may hold
/// what was said later the same day.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SourceTime(Timestamp);

/// A text that is none of the times a source gives.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{0:?} is no time: 2026-12-21, 2026-12-21T11:16Z, 2026-12-21T11:16:35Z or RFC 3339")]
pub struct SourceTimeError(String);

impl From<SourceTimeError> for Refusal {
    fn from(error: SourceTimeError) -> Refusal {
        Refusal::new(error.to_string())
    }
}

impl From<Timestamp> for SourceTime {
    /// The moment, cut to its second.
    fn from(at: Timestamp) -> SourceTime {
        SourceTime(Timestamp::from_second(at.as_second()).unwrap_or(at))
    }
}

impl FromStr for SourceTime {
    type Err = SourceTimeError;

    /// RFC 3339 with an offset, or a UTC day, minute or second with its `Z` optional (`co decision add`'s `--said`),
    /// a day or minute taken at its last second.
    fn from_str(text: &str) -> Result<SourceTime, SourceTimeError> {
        let refused = || SourceTimeError(text.to_owned());
        let utc = text.strip_suffix('Z').unwrap_or(text);
        let civil = match utc.len() {
            10 => utc
                .parse::<Date>()
                .map(|day| day.to_datetime(Time::constant(23, 59, 59, 0))),
            16 => utc
                .parse::<DateTime>()
                .and_then(|minute| minute.with().second(59).build()),
            19 => utc.parse::<DateTime>(),
            _ => return text.parse::<Timestamp>().map(SourceTime::from).map_err(|_| refused()),
        }
        .map_err(|_| refused())?;
        let at = civil.to_zoned(TimeZone::UTC).map_err(|_| refused())?.timestamp();
        Ok(SourceTime(at))
    }
}

impl fmt::Display for SourceTime {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// A source the curator's `read` serves: a fact `F148`, a decision `P-…` or `D-…`, a row of a task's lessons
/// `T-…/lessons.md:<line>`, or a memory file `memory:<project folder>/<file>.md`.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub enum SourceRef {
    /// A fact of the live store.
    Fact(FactId),
    /// A decision: one of the owner's, `P-…`, or a company one, `D-…`.
    Decision(String),
    /// A row of a task's `lessons.md`.
    Lesson {
        /// The task, `T-…`.
        task: String,
        /// The row's line in the file, from 1.
        line: usize,
    },
    /// A memory file in a Claude project's memory folder.
    Memory {
        /// The project's folder under `~/.claude/projects`.
        project: String,
        /// The file's name, `<name>.md`.
        file: String,
    },
}

/// The memory folder's index file, which lists the memories and is none itself.
const INDEX: &str = "MEMORY.md";
/// The Claude projects' folder under a home.
const PROJECTS: &str = ".claude/projects";

/// A memory file: a `.md` file other than the index, straight in a Claude project's `memory` folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MemoryFile {
    /// Its source, `memory:<project folder>/<file>.md`.
    pub source: SourceRef,
    /// Where it is.
    pub path: PathBuf,
}

impl MemoryFile {
    /// Whether `path` is the memory folder of a Claude project under `home`, or in one.
    pub fn is_in_folder(home: &Path, path: &Path) -> bool {
        let mut parts = path.strip_prefix(home.join(PROJECTS)).into_iter().flatten();
        parts.nth(1).is_some_and(|folder| folder == "memory")
    }
    /// The memory file at `path` under `home`'s Claude projects, when it is one.
    pub fn at(home: &Path, path: &Path) -> Option<MemoryFile> {
        let parts: Vec<&str> = path
            .strip_prefix(home.join(PROJECTS))
            .ok()?
            .components()
            .map(|part| match part {
                Component::Normal(name) => name.to_str(),
                _ => None,
            })
            .collect::<Option<_>>()?;
        match parts[..] {
            [project, "memory", file] if file.ends_with(".md") && file != INDEX => Some(MemoryFile {
                source: SourceRef::Memory {
                    project: project.to_owned(),
                    file: file.to_owned(),
                },
                path: path.to_owned(),
            }),
            _ => None,
        }
    }
}

/// The memory folders whose files reach the curator: the `memory` folder of each project `build/memory.toml`'s
/// `[intake]` lists, under a home.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MemoryFolders {
    home: PathBuf,
    projects: Vec<String>,
}

/// A memory folder that could not be listed.
#[derive(Debug, thiserror::Error)]
#[error("{}: {source}", folder.display())]
pub struct MemoryFolderError {
    folder: PathBuf,
    source: io::Error,
}

impl From<MemoryFolderError> for Refusal {
    fn from(error: MemoryFolderError) -> Refusal {
        Refusal::new(error.to_string())
    }
}

impl MemoryFolders {
    /// The memory folders of `projects`, each a folder name under `home`'s Claude projects.
    pub fn of(home: &Path, projects: Vec<String>) -> MemoryFolders {
        MemoryFolders {
            home: home.to_owned(),
            projects,
        }
    }

    /// Whether `file` is in one of its folders.
    pub fn holds(&self, file: &MemoryFile) -> bool {
        matches!(&file.source, SourceRef::Memory { project, .. } if self.projects.contains(project))
    }

    /// Each memory file in its folders, a folder at a time in the listed order, by name within it; a folder not made
    /// yet holds none.
    pub fn files(&self) -> Result<Vec<MemoryFile>, MemoryFolderError> {
        let mut files = Vec::new();
        for project in &self.projects {
            let folder = self.home.join(PROJECTS).join(project).join("memory");
            let unlisted = |source| MemoryFolderError {
                folder: folder.clone(),
                source,
            };
            let entries = match fs::read_dir(&folder) {
                Ok(entries) => entries,
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                Err(e) => return Err(unlisted(e)),
            };
            let mut found = Vec::new();
            for entry in entries {
                let entry = entry.map_err(unlisted)?;
                if entry.file_type().map_err(unlisted)?.is_file()
                    && let Some(file) = MemoryFile::at(&self.home, &entry.path())
                {
                    found.push(file);
                }
            }
            found.sort_by(|a, b| a.path.cmp(&b.path));
            files.extend(found);
        }
        Ok(files)
    }
}

/// The curator's intake while it is live: the queue its candidates go to, and the memory folders whose files reach it.
pub struct CuratorIntake {
    /// The curator's queue.
    pub queue: MemoryQueue,
    /// The memory folders whose files reach it.
    pub folders: MemoryFolders,
}

/// A text that names no source the curator reads.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{0:?} is no source: F148, P-0001, D-002, T-0003/lessons.md:12 or memory:<project folder>/<file>.md")]
pub struct SourceRefError(String);

impl FromStr for SourceRef {
    type Err = SourceRefError;

    fn from_str(text: &str) -> Result<SourceRef, SourceRefError> {
        let refused = || SourceRefError(text.to_owned());
        // `prefix` then one digit or more.
        let numbered = |text: &str, prefix: &str| {
            text.strip_prefix(prefix)
                .is_some_and(|digits| !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()))
        };
        // One entry of a folder: not empty, no `/`, not `.` or `..`.
        let entry = |name: &str| !name.is_empty() && !name.contains('/') && name != "." && name != "..";
        if let Some(path) = text.strip_prefix("memory:") {
            let (project, file) = path.split_once('/').ok_or_else(refused)?;
            return (entry(project) && entry(file) && file.ends_with(".md"))
                .then(|| SourceRef::Memory {
                    project: project.to_owned(),
                    file: file.to_owned(),
                })
                .ok_or_else(refused);
        }
        if let Some((task, line)) = text.split_once("/lessons.md:") {
            let line = line.parse().ok().filter(|line| *line > 0).ok_or_else(refused)?;
            return numbered(task, "T-")
                .then(|| SourceRef::Lesson {
                    task: task.to_owned(),
                    line,
                })
                .ok_or_else(refused);
        }
        if numbered(text, "P-") || numbered(text, "D-") {
            return Ok(SourceRef::Decision(text.to_owned()));
        }
        if numbered(text, "F") {
            return text.parse().map(SourceRef::Fact).map_err(|_| refused());
        }
        Err(refused())
    }
}

impl TryFrom<String> for SourceRef {
    type Error = SourceRefError;

    fn try_from(text: String) -> Result<SourceRef, SourceRefError> {
        text.parse()
    }
}

impl From<SourceRef> for String {
    fn from(source: SourceRef) -> String {
        source.to_string()
    }
}

impl fmt::Display for SourceRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SourceRef::Fact(id) => write!(f, "{id}"),
            SourceRef::Decision(id) => f.write_str(id),
            SourceRef::Lesson { task, line } => write!(f, "{task}/lessons.md:{line}"),
            SourceRef::Memory { project, file } => write!(f, "memory:{project}/{file}"),
        }
    }
}

/// What a candidate came from, as the curator reads it beside the candidate's text.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Origin {
    /// What it is.
    pub kind: OriginKind,
    /// The task it came from, `T-…`.
    pub task: Option<String>,
    /// How far its sender says it holds, when the sender names it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub level: Option<FactLevel>,
    /// The turn it came from: a session file and line, or a PR link.
    pub turn: Option<String>,
    /// Who sent it: the member, or the owner for a decision.
    pub who: Option<String>,
    /// When its source said it.
    pub said: SourceTime,
    /// The sources it rests on, its own first; none for a text no source the curator reads holds.
    pub sources: Vec<SourceRef>,
    /// The key last queued for the same source, when the source's text changed since: the curator may retire what
    /// that text gave, as this one is newer.
    #[serde(default)]
    pub revises: Option<MemoryKey>,
}

impl Origin {
    /// A candidate of `kind` that `who` sent, its source saying it at `said`, resting on `sources`, from no task or
    /// turn, naming no level and revising nothing until the queue finds an earlier text of its source.
    pub fn of(kind: OriginKind, who: Option<String>, said: SourceTime, sources: Vec<SourceRef>) -> Origin {
        Origin {
            kind,
            task: None,
            level: None,
            turn: None,
            who,
            said,
            sources,
            revises: None,
        }
    }
}
