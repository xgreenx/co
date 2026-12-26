//! How far the owner read the talk of each task and that at each row, the same on every device.

use std::collections::BTreeMap;
use std::fs::{File, OpenOptions};
use std::io::{self, Read as _, Write as _};
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use co_core::{At, Clock, Refusal, TaskId, Whole as _};
use co_ledger::decisions::RowName;
use co_messages::messages::room::{Part, Room};
use co_messages::msg::press::routes::KeepsSeen;
use co_sys::OwnFolder as _;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::place::{Number, Place};
use crate::talk::pieces::Piece;

/// The file's name in the folder of the owner's words.
const FILE: &str = "seen.jsonl";

/// A file of marks that does not read, or takes none.
#[derive(Debug, Error)]
pub enum SeenError {
    /// It could not be read or written.
    #[error("{path}: {source}")]
    Io {
        /// The file.
        path: PathBuf,
        /// Why.
        source: io::Error,
    },
}

/// A line of the file.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Line {
    /// When the file began. All that was said before counts as read.
    Began(At),
    /// The newest entry of a task's talk that the owner was shown.
    Seen { task: TaskId, place: Place },
    /// The newest entry at a row of a task's plan that the owner was shown.
    SeenRow { task: TaskId, row: RowName, place: Place },
}

/// How far each talk is read.
#[derive(Clone, Debug)]
pub(crate) struct Upto {
    began: Place,
    marks: BTreeMap<TaskId, Place>,
    rows: BTreeMap<(TaskId, RowName), Place>,
}

impl Upto {
    /// The place in the talk of `task` up to which it is read.
    fn of(&self, task: &TaskId) -> &Place {
        self.marks.get(task).unwrap_or(&self.began)
    }

    /// The place up to which what stands at `row` of `task` is read, by itself or with the whole talk.
    fn at_row(&self, task: &TaskId, row: &RowName) -> &Place {
        let alone = self.rows.get(&(task.clone(), row.clone()));
        alone.map_or(self.of(task), |alone| alone.max(self.of(task)))
    }

    /// Whether it leaves `piece`, which stands at `place` in the talk of `task`, unread.
    pub(crate) fn leaves(&self, task: &TaskId, place: &Place, piece: &Piece<'_>) -> bool {
        let read = match piece.row() {
            Some(row) => self.at_row(task, row),
            None => self.of(task),
        };
        place > read
    }
}

/// The file, open to append, and what it says.
#[derive(Debug)]
struct Log {
    path: PathBuf,
    file: File,
    /// How long the file is.
    end: u64,
    upto: Upto,
}

impl Log {
    /// The log in `folder`; a new one begins at `now`. A last line without its end, cut short as the daemon stopped, is
    /// cut off: the page sends its mark again. A line of a kind that a later `co` wrote is passed over.
    fn open(folder: &Path, now: At) -> Result<Log, SeenError> {
        let path = folder.join(FILE);
        let io = |source| SeenError::Io {
            path: path.clone(),
            source,
        };
        folder.make_own().map_err(io)?;
        let mut file = OpenOptions::new()
            .read(true)
            .append(true)
            .create(true)
            .mode(0o600)
            .open(&path)
            .map_err(io)?;
        let mut text = String::new();
        file.read_to_string(&mut text).map_err(io)?;
        let whole = text.rfind('\n').map_or(0, |last| last + 1);
        file.set_len(whole as u64).map_err(io)?;
        let mut log = Log {
            path: path.clone(),
            file,
            end: whole as u64,
            upto: Upto {
                began: Place::logged(now, Number::Line(0)),
                marks: BTreeMap::new(),
                rows: BTreeMap::new(),
            },
        };
        for (number, line) in (1..).zip(text[..whole].lines()) {
            match serde_json::from_str(line) {
                Ok(line) => log.fold(line),
                Err(error) => tracing::warn!(path = %path.display(), number, %error, "a mark does not read"),
            }
        }
        if whole == 0 {
            log.add(Line::Began(now))?;
        }
        Ok(log)
    }

    fn fold(&mut self, line: Line) {
        match line {
            Line::Began(at) => self.upto.began = Place::logged(at, Number::Line(0)),
            Line::Seen { task, place } => {
                self.upto.marks.insert(task, place);
            }
            Line::SeenRow { task, row, place } => {
                self.upto.rows.insert((task, row), place);
            }
        }
    }

    /// Writes `line` as the last one, on disk before it returns. A write that fails is cut off again.
    fn add(&mut self, line: Line) -> Result<(), SeenError> {
        let io = |source| SeenError::Io {
            path: self.path.clone(),
            source,
        };
        let mut text = serde_json::to_vec(&line).map_err(|source| io(source.into()))?;
        text.push(b'\n');
        if let Err(source) = self.file.write_all(&text).and_then(|()| self.file.sync_all()) {
            if let Err(error) = self.file.set_len(self.end) {
                tracing::warn!(path = %self.path.display(), %error, "a failed write could not be cut off");
            }
            return Err(io(source));
        }
        self.end += text.len() as u64;
        self.fold(line);
        Ok(())
    }
}

/// How far the owner read each talk.
pub struct Seen {
    /// The log, or why it does not read: the page shows everything else meanwhile.
    log: Result<Mutex<Log>, String>,
    room: Arc<Room>,
    clock: Arc<dyn Clock + Send + Sync>,
}

impl Seen {
    /// The marks in `folder`, the one of the owner's words, whose followers hear of a new one through `room`. Without a
    /// file yet, all that was said before now counts as read.
    pub fn open(folder: &Path, room: Arc<Room>, clock: Arc<dyn Clock + Send + Sync>) -> Seen {
        let log = Log::open(folder, clock.now().into()).map(Mutex::new).map_err(|error| {
            tracing::warn!(%error, "how far the owner read does not read: nothing counts as unread");
            error.to_string()
        });
        Seen { log, room, clock }
    }

    fn log(&self) -> Result<&Mutex<Log>, Refusal> {
        self.log.as_ref().map_err(|why| Refusal::new(why.clone()))
    }

    /// How far each talk is read now.
    pub(crate) fn upto(&self) -> Result<Upto, Refusal> {
        Ok(self.log()?.lock().whole().upto.clone())
    }
}

impl KeepsSeen for Seen {
    /// Marks the talk of `task`, or that at its `row` alone, as read up to `place`; one that is read as far already stays so. A place that is still to
    /// come is refused, or what comes before it would never count as unread.
    fn seen(&self, task: &TaskId, row: Option<&RowName>, place: &str) -> Result<(), Refusal> {
        let place: Place = place.parse().map_err(Refusal::of)?;
        if place.comes_after(self.clock.now()) {
            return Err(Refusal::new("no entry of a talk stands there yet"));
        }
        let mut log = self.log()?.lock().whole();
        let read = row.map_or(log.upto.of(task), |row| log.upto.at_row(task, row));
        if place <= *read {
            return Ok(());
        }
        let task = task.clone();
        let line = match row.cloned() {
            Some(row) => Line::SeenRow { task, row, place },
            None => Line::Seen { task, place },
        };
        log.add(line).map_err(Refusal::of)?;
        drop(log);
        self.room.moved(Part::Answers);
        Ok(())
    }
}
