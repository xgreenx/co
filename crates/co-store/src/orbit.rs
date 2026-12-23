//! The orbit of each open task: how soon it is wanted, as it was last placed.

use std::borrow::Borrow;
use std::fmt;
use std::str::FromStr;

use co_core::{At, Refusal, StoreJson, TaskId, json_lines};
use indexmap::IndexMap;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::store::{Store, StoreError};
use crate::task::{LoadError, Task, Tasks};

/// The folder of the log of moves.
pub const FOLDER: &str = "ranks";

/// How soon an open task is wanted, the soonest first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Orbit {
    /// Work on it goes before all else.
    Now,
    /// It comes once a task on [`Orbit::Now`] leaves room.
    Next,
    /// It waits.
    Later,
}

impl Orbit {
    /// Every orbit, the soonest first.
    const ALL: [Orbit; 3] = [Orbit::Now, Orbit::Next, Orbit::Later];
}

impl fmt::Display for Orbit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Orbit::Now => "now",
            Orbit::Next => "next",
            Orbit::Later => "later",
        })
    }
}

impl FromStr for Orbit {
    type Err = Refusal;

    fn from_str(text: &str) -> Result<Orbit, Refusal> {
        Orbit::ALL
            .into_iter()
            .find(|orbit| orbit.to_string() == text)
            .ok_or_else(|| Refusal::new(format!("no orbit {text:?}; orbits: now, next, later")))
    }
}

/// Why the log of moves does not read, or a move is not written.
#[derive(Debug, Error)]
pub enum OrbitError {
    /// The move is refused.
    #[error(transparent)]
    Refused(#[from] Refusal),
    /// A line of the log does not read.
    #[error("{FOLDER}/events.jsonl line {line}: {source}")]
    Line {
        /// Its number, from 1.
        line: usize,
        /// Why.
        source: serde_json::Error,
    },
    /// A move writes as no line.
    #[error("a move writes as no line: {0}")]
    Unwritten(#[source] serde_json::Error),
    /// The task to move does not load.
    #[error(transparent)]
    Task(#[from] LoadError),
    /// The store could not be read or written.
    #[error(transparent)]
    Store(#[from] StoreError),
}

impl From<OrbitError> for Refusal {
    fn from(error: OrbitError) -> Refusal {
        Refusal::new(error.to_string())
    }
}

/// The version of the log's lines. A newer one may mean something else, so it does not read.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(try_from = "u32", into = "u32")]
struct Version;

impl TryFrom<u32> for Version {
    type Error = String;

    fn try_from(v: u32) -> Result<Version, String> {
        match v {
            1 => Ok(Version),
            v => Err(format!("version {v}, where co reads version 1")),
        }
    }
}

impl From<Version> for u32 {
    fn from(_: Version) -> u32 {
        1
    }
}

/// A task placed on an orbit.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Move {
    /// When.
    pub at: At,
    /// The member that placed it.
    pub session: String,
    /// The task.
    pub task: TaskId,
    /// The orbit it stands on since.
    pub to: Orbit,
}

/// What a line of the log holds.
#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
enum Entry {
    /// A move.
    Moved(Move),
    /// Another kind, which places no task.
    #[serde(other)]
    Other,
}

/// A line of the log.
#[derive(Serialize, Deserialize)]
struct Line {
    v: Version,
    #[serde(flatten)]
    entry: Entry,
}

/// Where a task stands, and since when.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Place {
    /// Its orbit.
    pub orbit: Orbit,
    /// When it was last placed there.
    pub since: At,
}

/// The newest move of each task that was ever placed, in the order they were made.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Orbits(IndexMap<String, Place>);

impl FromStr for Orbits {
    type Err = OrbitError;

    fn from_str(text: &str) -> Result<Orbits, OrbitError> {
        let mut places = IndexMap::new();
        for (line, text) in (1..).zip(json_lines(text)) {
            if text.trim().is_empty() {
                continue;
            }
            let Line { v: _, entry } =
                serde_json::from_str(text).map_err(|source| OrbitError::Line { line, source })?;
            if let Entry::Moved(Move { at, task, to, .. }) = entry {
                let task = String::from(task);
                // Taken out first, so that it goes behind every task moved before.
                places.shift_remove(&task);
                places.insert(task, Place { orbit: to, since: at });
            }
        }
        Ok(Orbits(places))
    }
}

impl Orbits {
    /// The orbits in `store`'s log.
    pub fn of(store: &Store) -> Result<Orbits, OrbitError> {
        store.read_log(FOLDER)?.parse()
    }

    /// Where `task` stands; none while nobody has placed it, and none once it is closed.
    pub fn place(&self, task: &Task) -> Option<Place> {
        self.0.get(&task.id).copied().filter(|_| task.open())
    }

    /// Puts `tasks` in the list's order: the open ones by orbit, on each the longest placed first, then those without
    /// a place by id, then the closed ones by id.
    pub fn sort(&self, tasks: &mut [impl Borrow<Task>]) {
        tasks.sort_by_cached_key(|task| {
            let task: &Task = task.borrow();
            let place = self
                .place(task)
                .map(|place| (place.orbit, self.0.get_index_of(&task.id)));
            (!task.open(), place.is_none(), place, task.id.clone())
        });
    }
}

impl Store {
    /// Places an open task last on an orbit.
    pub fn move_to_orbit(&self, moved: Move) -> Result<(), OrbitError> {
        self.write(|write| {
            let (id, to) = (moved.task.as_str().to_owned(), moved.to);
            if !write.load(&id)?.open() {
                return Err(Refusal::new(format!("{id} is closed; only an open task has an orbit")).into());
            }
            // The whole log reads before a line joins it: one that does not read would hide this move too.
            write.read_log(FOLDER)?.parse::<Orbits>()?;
            let entry = Entry::Moved(moved);
            let line = StoreJson { ascii: true }
                .write(&Line { v: Version, entry })
                .map_err(OrbitError::Unwritten)?;
            write.add_lines(FOLDER, &[line], &format!("{id} {to}"))?;
            Ok(())
        })
    }
}
