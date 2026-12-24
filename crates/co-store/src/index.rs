//! Every task of the store, folded once from its log and kept current from where that log was last read.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::os::unix::fs::MetadataExt;
use std::path::PathBuf;
use std::sync::Arc;

use co_core::{Event, FileStamp, Subject, TaskId, json_lines};
use thiserror::Error;

use crate::store::{CURRENT, OnDisk, Store, StoreError};
use crate::task::{Listing, LoadError, Task, TaskError, Tasks};

/// More than one open task holds the subject.
#[derive(Debug, Error)]
#[error("{subject} is held by more than one open task: {}", tasks.join(", "))]
pub struct Shared {
    /// The PR link or subject.
    pub subject: Subject,
    /// The open tasks holding it.
    pub tasks: Vec<String>,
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
    task: Arc<Task>,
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
            let number = self.task.events.len() + 1;
            let applied = log.event(line, self.lines).and_then(|event| match event {
                Some(event) => Arc::make_mut(&mut self.task)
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

/// Every task that loads, by id, and why each one that does not load does not.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Index {
    tasks: BTreeMap<String, Kept>,
    broken: BTreeMap<String, String>,
    /// How each task's log stood when [`Index::follow`] last read it.
    stamps: BTreeMap<String, FileStamp>,
}

impl Index {
    /// Brings `index` to what `store` holds now, by a look at each log's stamp: a log that grew is read on from where
    /// it was left, one that changed otherwise is folded again whole, and one that is gone is dropped. Whoever holds
    /// the index from before keeps it as it was, and shares each task that did not change.
    pub(crate) fn follow(index: &mut Arc<Index>, store: &Store) -> Result<(), StoreError> {
        let stamps = store.stamps()?;
        if stamps == index.stamps {
            return Ok(());
        }
        let index = Arc::make_mut(index);
        let gone = index.stamps.keys().filter(|id| !stamps.contains_key(*id));
        for id in gone.cloned().collect::<Vec<_>>() {
            index.update(store, &id)?;
            index.stamps.remove(&id);
        }
        for (id, stamp) in stamps {
            let before = index.stamps.get(&id);
            if before == Some(&stamp) {
                continue;
            }
            if !before.is_some_and(|before| stamp.length > before.length) {
                index.tasks.remove(&id);
            }
            index.update(store, &id)?;
            if !index.tasks.contains_key(&id) && !index.broken.contains_key(&id) {
                index.broken.insert(id.clone(), store.no_task(&id).to_string());
            }
            index.stamps.insert(id, stamp);
        }
        Ok(())
    }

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
                let kept = Kept {
                    read: read as u64,
                    lines: lines.len(),
                    last,
                    file: log.id,
                    task: Arc::new(task),
                };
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
        self.tasks.values().map(|kept| &*kept.task)
    }

    /// The task `id`; none where there is none or its log does not load.
    pub fn task(&self, id: &TaskId) -> Option<&Task> {
        self.tasks.get(id.as_str()).map(|kept| &*kept.task)
    }

    /// Every task that loads, shared, and why each other one does not load.
    pub(crate) fn listing(&self) -> Listing {
        Listing {
            tasks: self.tasks.values().map(|kept| Arc::clone(&kept.task)).collect(),
            broken: self.broken.clone(),
        }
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
    pub fn task_of(&self, subject: &Subject) -> Result<Option<&Task>, Shared> {
        let holding: Vec<&Task> = self.tasks().filter(|task| task.holds(subject)).collect();
        let open: Vec<&Task> = holding.iter().copied().filter(|task| task.open()).collect();
        match open.as_slice() {
            [] => Ok(holding.first().copied()),
            [task] => Ok(Some(task)),
            _ => Err(Shared {
                subject: subject.clone(),
                tasks: open.iter().map(|task| task.id.clone()).collect(),
            }),
        }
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
