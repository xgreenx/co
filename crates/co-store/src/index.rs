//! Every task of the store, folded once from its log and kept current from where that log was last read, for the
//! lookups across tasks the daemon answers: the task that links a PR or holds a subject, who holds a role in an open
//! task, the tasks citing an id, and the open tasks a member is on.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::os::unix::fs::MetadataExt;
use std::path::PathBuf;

use co_core::{Event, IdError, StoreJson, TaskId, json_lines};
use serde::de::{self, DeserializeSeed, Deserializer, MapAccess, SeqAccess, Visitor};
use thiserror::Error;

use crate::store::{CURRENT, OnDisk, Store, StoreError};
use crate::task::{LoadError, Task, TaskError, TaskFile, Tasks};

mod answer;

pub use answer::Lookups;

/// A lookup the index could not answer.
#[derive(Debug, Error)]
pub enum IndexError {
    /// A log that does not load names the member, which may hold a place in its task.
    #[error("{0}")]
    Unreadable(String),
    /// A text asked as a cited id that is no `P-`, `D-`, `M-` or `T-` id.
    #[error("{0:?} is no P-, D-, M- or T- id")]
    NoId(String),
    /// A task the store holds under an id no `TaskId` takes.
    #[error(transparent)]
    Id(#[from] IdError),
    /// More than one open task holds the subject.
    #[error("{subject} is held by more than one open task: {}", tasks.join(", "))]
    Shared {
        /// The PR link or subject.
        subject: String,
        /// The open tasks holding it.
        tasks: Vec<String>,
    },
    /// A member's name writes as no JSON string.
    #[error("a name writes as no JSON string: {0}")]
    Name(#[from] serde_json::Error),
    /// The store could not be read.
    #[error(transparent)]
    Store(#[from] StoreError),
}

/// A member holding a role in an open task.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Holder<'i> {
    /// The task.
    pub task: &'i str,
    /// The member's session id.
    pub member: &'i str,
    /// The member's name on the staff; none for a session the task never named, the manager's.
    pub name: Option<&'i str>,
}

/// A task's log as far as the index read it, and the task its lines fold to.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Kept {
    /// The bytes read: every complete line, so a write cut off mid-line is read once it ends.
    read: u64,
    /// The lines read.
    lines: usize,
    /// The last line read, with its end: a log whose bytes there differ was written over, and is folded again.
    last: Vec<u8>,
    /// The file read: git and a write by rename put a new file in its place, which is folded again.
    file: FileId,
    /// The ids its lines cite: `P-`, `D-`, `M-` and `T-` and their digits.
    cited: BTreeSet<String>,
    task: Task,
}

/// What reading on from where a log was last read found.
enum Advance {
    /// The new lines, folded onto the task.
    Read,
    /// The bytes read before differ: the log was written over.
    WrittenOver,
    /// A new line reads as no event, or folds to no task.
    Broken(LoadError),
}

impl Kept {
    /// The complete lines written to `log` since it was last read, folded onto the task.
    fn advance(&mut self, log: &mut Log) -> Result<Advance, StoreError> {
        if log.id != self.file {
            return Ok(Advance::WrittenOver);
        }
        let tail = log.from(self.read - self.last.len() as u64)?;
        let Some(added) = tail.strip_prefix(self.last.as_slice()) else {
            return Ok(Advance::WrittenOver);
        };
        let Lines { text, read, last } = Lines::of(added);
        for line in json_lines(&text) {
            self.lines += 1;
            Citing(&mut self.cited).line(line);
            let number = self.task.events.len() + 1;
            let applied = log.event(line, self.lines).and_then(|event| match event {
                Some(event) => self
                    .task
                    .apply(event)
                    .map_err(|source| log.fold_error(TaskError::Step { number, source })),
                None => Ok(()),
            });
            if let Err(error) = applied {
                return Ok(Advance::Broken(error));
            }
        }
        if !last.is_empty() {
            self.last = last;
        }
        self.read += read as u64;
        Ok(Advance::Read)
    }
}

/// The ids a log line's strings cite, keys and values alike, each read decoded: an id after an escaped line break or
/// tab stands alone, as it does in the text the line holds.
struct Citing<'c>(&'c mut BTreeSet<String>);

impl Citing<'_> {
    /// Keeps the ids `line` cites. A line that is no JSON cites none: the event read of the same line refuses it.
    fn line(self, line: &str) {
        let _ = self.deserialize(&mut serde_json::Deserializer::from_str(line));
    }

    /// Keeps the ids `text` cites: a `P`, `D`, `M` or `T`, a dash and digits, with no letter or digit either side.
    fn text(&mut self, text: &str) {
        let bytes = text.as_bytes();
        for (at, byte) in bytes.iter().enumerate() {
            let starts = b"PDMT".contains(byte) && (at == 0 || !bytes[at - 1].is_ascii_alphanumeric());
            if !starts || bytes.get(at + 1) != Some(&b'-') {
                continue;
            }
            let digits = bytes[at + 2..].iter().take_while(|b| b.is_ascii_digit()).count();
            let end = at + 2 + digits;
            if digits > 0 && !bytes.get(end).is_some_and(u8::is_ascii_alphanumeric) {
                self.0.insert(text[at..end].to_owned());
            }
        }
    }
}

impl<'de> DeserializeSeed<'de> for Citing<'_> {
    type Value = ();

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<(), D::Error> {
        deserializer.deserialize_any(self)
    }
}

impl<'de> Visitor<'de> for Citing<'_> {
    type Value = ();

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a JSON value")
    }

    fn visit_str<E: de::Error>(mut self, text: &str) -> Result<(), E> {
        self.text(text);
        Ok(())
    }

    fn visit_bool<E: de::Error>(self, _: bool) -> Result<(), E> {
        Ok(())
    }

    fn visit_i64<E: de::Error>(self, _: i64) -> Result<(), E> {
        Ok(())
    }

    fn visit_u64<E: de::Error>(self, _: u64) -> Result<(), E> {
        Ok(())
    }

    fn visit_f64<E: de::Error>(self, _: f64) -> Result<(), E> {
        Ok(())
    }

    fn visit_unit<E: de::Error>(self) -> Result<(), E> {
        Ok(())
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<(), A::Error> {
        while seq.next_element_seed(Citing(&mut *self.0))?.is_some() {}
        Ok(())
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<(), A::Error> {
        while map.next_key_seed(Citing(&mut *self.0))?.is_some() {
            map.next_value_seed(Citing(&mut *self.0))?;
        }
        Ok(())
    }
}

/// Every task that loads, by id, and why each one that does not load does not.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Index {
    tasks: BTreeMap<String, Kept>,
    broken: BTreeMap<String, String>,
}

impl Index {
    /// Every task of `store`, each log folded whole.
    pub fn of(store: &Store) -> Result<Index, StoreError> {
        let mut index = Index::default();
        for task_id in store.folders()?.into_iter().filter(|name| Task::is_id(name)) {
            index.fold(store, &task_id)?;
        }
        Ok(index)
    }

    /// Takes in what was written to `task_id`'s log since it was last read: the new lines folded onto its task, or
    /// the whole log folded again when it was written over or did not load, and the task dropped when its log is gone.
    pub fn update(&mut self, store: &Store, task_id: &str) -> Result<(), StoreError> {
        if !Task::is_id(task_id) {
            return Ok(());
        }
        let Some(mut log) = Log::open(store, task_id)? else {
            self.tasks.remove(task_id);
            self.broken.remove(task_id);
            return Ok(());
        };
        let Some(mut kept) = self.tasks.remove(task_id) else {
            return self.fold(store, task_id);
        };
        match kept.advance(&mut log) {
            Ok(Advance::Read) => {
                self.tasks.insert(task_id.to_owned(), kept);
                Ok(())
            }
            Ok(Advance::WrittenOver) => self.fold(store, task_id),
            Ok(Advance::Broken(error)) => {
                self.broken.insert(task_id.to_owned(), error.to_string());
                Ok(())
            }
            Err(error) => {
                self.tasks.insert(task_id.to_owned(), kept);
                Err(error)
            }
        }
    }

    /// `task_id`'s whole log folded again.
    fn fold(&mut self, store: &Store, task_id: &str) -> Result<(), StoreError> {
        self.tasks.remove(task_id);
        self.broken.remove(task_id);
        let Some(mut log) = Log::open(store, task_id)? else {
            return Ok(());
        };
        let data = log.from(0)?;
        let Lines { text, read, last } = Lines::of(&data);
        let lines = json_lines(&text);
        let events: Result<Vec<Event>, LoadError> = (1..)
            .zip(&lines)
            .filter_map(|(number, line)| log.event(line, number).transpose())
            .collect();
        let folded = events.and_then(|events| Task::fold(task_id, events).map_err(|source| log.fold_error(source)));
        match folded {
            Ok(task) => {
                let mut kept = Kept {
                    read: read as u64,
                    lines: lines.len(),
                    last,
                    file: log.id,
                    cited: BTreeSet::new(),
                    task,
                };
                for line in &lines {
                    Citing(&mut kept.cited).line(line);
                }
                self.tasks.insert(task_id.to_owned(), kept);
            }
            Err(error) => {
                self.broken.insert(task_id.to_owned(), error.to_string());
            }
        }
        Ok(())
    }

    /// Every task that loads, in id order.
    pub fn tasks(&self) -> impl Iterator<Item = &Task> {
        self.tasks.values().map(|kept| &kept.task)
    }

    /// The id of each task.
    pub fn ids(&self) -> Vec<TaskId> {
        self.tasks().filter_map(|task| task.id.parse().ok()).collect()
    }

    /// Each task whose log does not load, with why.
    pub fn broken(&self) -> &BTreeMap<String, String> {
        &self.broken
    }

    /// The open tasks, in id order.
    pub fn open(&self) -> impl Iterator<Item = &Task> {
        self.tasks().filter(|task| task.open())
    }

    /// The task that links a PR or holds verdicts on `subject`: the open one, else a closed one, since a PR only
    /// closed tasks hold may link to a new task. Two open tasks holding it refuse.
    pub fn task_of(&self, subject: &str) -> Result<Option<&Task>, IndexError> {
        let holding: Vec<&Task> = self.tasks().filter(|task| task.subjects().contains(subject)).collect();
        let open: Vec<&Task> = holding.iter().copied().filter(|task| task.open()).collect();
        match open.as_slice() {
            [] => Ok(holding.first().copied()),
            [task] => Ok(Some(task)),
            _ => Err(IndexError::Shared {
                subject: subject.to_owned(),
                tasks: open.iter().map(|task| task.id.clone()).collect(),
            }),
        }
    }

    /// The members holding `role` in an open task, task by task in id order.
    pub fn holders<'i>(&'i self, role: &'i str) -> impl Iterator<Item = Holder<'i>> {
        self.open().flat_map(move |task| {
            let members = task.members.iter().filter(move |(_, held)| *held == role);
            members.map(|(member, _)| Holder {
                task: &task.id,
                member,
                name: task.names.get(member).map(String::as_str),
            })
        })
    }

    /// The tasks whose log cites `id`, a `P-`, `D-`, `M-` or `T-` id, in id order.
    pub fn citing<'i>(&'i self, id: &'i str) -> impl Iterator<Item = &'i Task> {
        self.tasks
            .values()
            .filter(move |kept| kept.cited.contains(id))
            .map(|kept| &kept.task)
    }

    /// The open tasks a member named `name` is on, with its role in each. A log that does not load and names the
    /// member refuses the lookup: the member may hold a place there.
    pub fn memberships(&self, store: &Store, name: &str) -> Result<Vec<(&Task, &str)>, IndexError> {
        let found = self
            .open()
            .flat_map(|task| {
                let roles: BTreeSet<&str> = task
                    .names
                    .iter()
                    .filter(|(_, named)| *named == name)
                    .filter_map(|(member, _)| task.members.get(member).map(String::as_str))
                    .collect();
                roles.into_iter().map(move |role| (task, role))
            })
            .collect();
        self.none_unread_name(store, name)?;
        Ok(found)
    }

    /// Refuses when a log that does not load names `name` as a JSON string, written with its characters as they are
    /// or with each past ASCII escaped, as the log's older lines are.
    fn none_unread_name(&self, store: &Store, name: &str) -> Result<(), IndexError> {
        let spellings = [serde_json::to_string(name)?, StoreJson { ascii: true }.write(name)?];
        for (task_id, error) in &self.broken {
            let log = store.text(task_id, TaskFile::Log)?;
            if spellings.iter().any(|spelt| log.contains(spelt.as_str())) {
                return Err(IndexError::Unreadable(error.clone()));
            }
        }
        Ok(())
    }
}

/// The complete lines of a log's bytes.
struct Lines {
    /// As text: a byte that is no UTF-8 reads as U+FFFD, three bytes long.
    text: String,
    /// Their length in bytes.
    read: usize,
    /// The last of them with its end, as its bytes stand in the log; empty when there is none.
    last: Vec<u8>,
}

impl Lines {
    /// The complete lines of `data`.
    fn of(data: &[u8]) -> Lines {
        let read = data.iter().rposition(|byte| *byte == b'\n').map_or(0, |end| end + 1);
        let lines = &data[..read];
        let start = lines[..read.saturating_sub(1)]
            .iter()
            .rposition(|byte| *byte == b'\n')
            .map_or(0, |end| end + 1);
        Lines {
            text: String::from_utf8_lossy(lines).into_owned(),
            read,
            last: lines[start..].to_vec(),
        }
    }
}

/// A file on its disk, whatever its name: the device and the inode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct FileId {
    device: u64,
    inode: u64,
}

/// A task's log, open for reading, and how a load names its errors.
struct Log {
    file: File,
    id: FileId,
    /// The file on disk.
    full: PathBuf,
    place: String,
    /// The log inside the store.
    path: String,
}

impl Log {
    /// `task_id`'s log; none when its folder holds none, or holds a link or a named pipe in its place, as the store's
    /// own reads take it.
    fn open(store: &Store, task_id: &str) -> Result<Option<Log>, StoreError> {
        let path = format!("{task_id}/{CURRENT}");
        let full = store.root().join(&path);
        let opened = OnDisk(&full).open().and_then(|file| {
            let Some(file) = file else {
                return Ok(None);
            };
            let metadata = file.metadata()?;
            let id = FileId {
                device: metadata.dev(),
                inode: metadata.ino(),
            };
            Ok(Some((file, id)))
        });
        match opened {
            Ok(Some((file, id))) => Ok(Some(Log {
                file,
                id,
                full,
                place: store.place(),
                path,
            })),
            Ok(None) => Ok(None),
            Err(source) => Err(StoreError::Io { path: full, source }),
        }
    }

    /// The log's bytes from `offset` to its end.
    fn from(&mut self, offset: u64) -> Result<Vec<u8>, StoreError> {
        let mut data = Vec::new();
        self.file
            .seek(SeekFrom::Start(offset))
            .and_then(|_| self.file.read_to_end(&mut data))
            .map_err(|source| StoreError::Io {
                path: self.full.clone(),
                source,
            })?;
        Ok(data)
    }

    /// Line `number`'s event; none for a kind this version does not know.
    fn event(&self, line: &str, number: usize) -> Result<Option<Event>, LoadError> {
        Event::from_json(line).map_err(|source| LoadError::Line {
            place: self.place.clone(),
            path: self.path.clone(),
            line: number,
            source,
        })
    }

    /// That the log's events fold to no task.
    fn fold_error(&self, source: TaskError) -> LoadError {
        LoadError::Fold {
            place: self.place.clone(),
            path: self.path.clone(),
            source,
        }
    }
}
