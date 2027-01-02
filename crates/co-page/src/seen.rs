//! How far the owner read the talk of each task and that at each row, the same on every device.

use std::{
    collections::BTreeMap,
    io,
    path::Path,
    sync::{
        Arc,
        Mutex,
    },
};

use co_core::{
    At,
    Clock,
    Refusal,
    TaskId,
    Whole as _,
};
use co_ledger::decisions::RowName;
use co_messages::{
    lines::{
        OwnLines,
        OwnLinesError,
    },
    messages::room::{
        Part,
        Room,
    },
    msg::press::routes::KeepsSeen,
};
use serde::{
    Deserialize,
    Serialize,
};

use crate::{
    place::{
        Number,
        Place,
    },
    talk::pieces::Piece,
};

/// The file's name in the folder of the owner's words.
const FILE: &str = "seen.jsonl";

/// A line of the file.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Line {
    /// When the file began. All that was said before counts as read.
    Began(At),
    /// The newest entry of a task's talk that the owner was shown.
    Seen { task: TaskId, place: Place },
    /// The newest entry at a row of a task's plan that the owner was shown.
    SeenRow {
        task: TaskId,
        row: RowName,
        place: Place,
    },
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
        match piece {
            // A day is as unread as any of its merges.
            Piece::Merged(merges) => {
                let mut merges = merges.iter();
                merges.any(|merge| self.passes(task, &merge.rows, &merge.place()))
            }
            _ => self.passes(task, piece.row(), place),
        }
    }

    /// Whether `place` lies above all that the owner was shown of `task` as a whole and at each of `rows`.
    pub(crate) fn passes<'r>(
        &self,
        task: &TaskId,
        rows: impl IntoIterator<Item = &'r RowName>,
        place: &Place,
    ) -> bool {
        let mut rows = rows.into_iter();
        place > self.of(task) && rows.all(|row| place > self.at_row(task, row))
    }
}

/// The file, open to append, and what it says.
#[derive(Debug)]
struct Log {
    lines: OwnLines,
    upto: Upto,
}

impl Log {
    /// The log in `folder`; a new one begins at `now`. The page sends a mark that was cut off again. A line of a kind
    /// that a later `co` wrote is passed over.
    fn open(folder: &Path, now: At) -> Result<Log, OwnLinesError> {
        let (lines, text) = OwnLines::open(folder, FILE)?;
        let text = String::from_utf8(text).map_err(|error| {
            lines.error(io::Error::new(io::ErrorKind::InvalidData, error))
        })?;
        let mut log = Log {
            lines,
            upto: Upto {
                began: Place::logged(now, Number::Line(0)),
                marks: BTreeMap::new(),
                rows: BTreeMap::new(),
            },
        };
        for (number, line) in (1..).zip(text.lines()) {
            match serde_json::from_str(line) {
                Ok(line) => log.fold(line),
                Err(error) => {
                    tracing::warn!(path = %log.lines.path().display(), number, %error, "a mark does not read");
                }
            }
        }
        if text.is_empty() {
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

    /// Writes `line` as the last one, on disk before it returns.
    fn add(&mut self, line: Line) -> Result<(), OwnLinesError> {
        self.lines.add(&line)?;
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
    pub fn open(
        folder: &Path,
        room: Arc<Room>,
        clock: Arc<dyn Clock + Send + Sync>,
    ) -> Seen {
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
    fn seen(
        &self,
        task: &TaskId,
        row: Option<&RowName>,
        place: &str,
    ) -> Result<(), Refusal> {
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
