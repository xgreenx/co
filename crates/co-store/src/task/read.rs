//! Task folders to read: the store on disk, a write in progress, or one commit of the store's branch.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use co_core::{Event, EventError, Refuses, Subject, json_lines};
use thiserror::Error;

use super::{Task, TaskError, TaskFile};
use crate::store::{CURRENT, StoreError};

/// A task log that folds to no task.
#[derive(Debug, Error)]
pub enum LoadError {
    /// No log of that task.
    #[error("no task {task} in {place}")]
    NoTask {
        /// The id asked for.
        task: String,
        /// Where it was looked for.
        place: String,
    },
    /// A line reads as no event.
    #[error("{place}/{path}:{line}: {source}")]
    Line {
        /// Where the tasks are.
        place: String,
        /// The log, inside the store.
        path: String,
        /// The line's number, from 1.
        line: usize,
        /// Why.
        #[source]
        source: EventError,
    },
    /// The events fold to no task.
    #[error("{place}/{path}: {source}")]
    Fold {
        /// Where the tasks are.
        place: String,
        /// The log, inside the store.
        path: String,
        /// Why.
        #[source]
        source: TaskError,
    },
    /// An event that writes as no line.
    #[error("the event writes as no line: {0}")]
    Unwritten(#[source] EventError),
    /// The store could not be read.
    #[error(transparent)]
    Store(#[from] StoreError),
}

impl Refuses for LoadError {}

/// Every readable task, by id, and why each unreadable one does not load.
#[derive(Debug, Default)]
pub struct Listing {
    /// The tasks that load, in id order; a store's own are shared with its index.
    pub tasks: Vec<Arc<Task>>,
    /// Each task whose log does not load, with why.
    pub broken: BTreeMap<String, String>,
}

impl Listing {
    /// The tasks that load, in id order.
    pub fn iter(&self) -> impl Iterator<Item = &Task> {
        self.tasks.iter().map(|task| &**task)
    }

    /// The task that links a PR or holds verdicts on `subject`: the first open one, else the first closed one, since a
    /// PR only closed tasks hold may link to a new task.
    pub fn task_of(&self, subject: &Subject) -> Option<&Task> {
        let mut holding = self.iter().filter(|task| task.holds(subject));
        let first = holding.next()?;
        if first.open() {
            return Some(first);
        }
        Some(holding.find(|task| task.open()).unwrap_or(first))
    }
}

/// Task folders to read.
pub trait Tasks {
    /// Where the tasks are, as an error names it.
    fn place(&self) -> String;

    /// A file's content; none when there is none.
    fn read(&self, path: &str) -> Result<Option<Vec<u8>>, StoreError>;

    /// The contents of `paths`, in their order; none for one that is missing. A store that can read many at once asks
    /// once for all of them.
    fn read_many(&self, paths: &[String]) -> Result<Vec<Option<Vec<u8>>>, StoreError> {
        paths.iter().map(|path| self.read(path)).collect()
    }

    /// The folders that hold an event log.
    fn folders(&self) -> Result<BTreeSet<String>, StoreError>;

    /// Whether the tasks hold a file spelt `path`.
    fn listed(&self, path: &str) -> Result<bool, StoreError> {
        Ok(self.read(path)?.is_some())
    }

    /// The text of `file` in a task's folder, empty when it is missing.
    fn text(&self, task_id: &str, file: TaskFile) -> Result<String, StoreError> {
        self.text_at(&format!("{task_id}/{file}"))
    }

    /// The text of the file spelt `path`, empty when it is missing.
    fn text_at(&self, path: &str) -> Result<String, StoreError> {
        let data = self.read(path)?.unwrap_or_default();
        Ok(String::from_utf8_lossy(&data).into_owned())
    }

    /// A task log's events, a line cut short at its end, as a write cut off leaves it, among them.
    fn events(&self, task_id: &str) -> Result<Vec<Event>, LoadError> {
        let path = format!("{}/{CURRENT}", self.spelt(task_id)?);
        let data = self.read(&path)?.unwrap_or_default();
        self.events_in(path, &data)
    }

    /// The events `data`, the log at `path`, holds.
    fn events_in(&self, path: String, data: &[u8]) -> Result<Vec<Event>, LoadError> {
        let text = String::from_utf8_lossy(data);
        let mut events = Vec::new();
        for (line, text) in (1..).zip(json_lines(&text)) {
            match Event::from_json(text) {
                Ok(event) => events.extend(event),
                Err(source) => {
                    let place = self.place();
                    return Err(LoadError::Line {
                        place,
                        path,
                        line,
                        source,
                    });
                }
            }
        }
        Ok(events)
    }

    /// The task its log folds to.
    fn load(&self, task_id: &str) -> Result<Task, LoadError> {
        let path = format!("{}/{CURRENT}", self.spelt(task_id)?);
        let data = self.read(&path)?.ok_or_else(|| self.no_task(task_id))?;
        self.fold(task_id, &data)
    }

    /// The task `data`, the log of `task_id`, folds to.
    fn fold(&self, task_id: &str, data: &[u8]) -> Result<Task, LoadError> {
        let path = format!("{task_id}/{CURRENT}");
        let events = self.events_in(path.clone(), data)?;
        Task::fold(task_id, events).map_err(|source| LoadError::Fold {
            place: self.place(),
            path,
            source,
        })
    }

    /// Every task folder's task, in id order, and why each one that does not load does not.
    fn tasks(&self) -> Result<Listing, StoreError> {
        let mut listing = Listing::default();
        for task_id in self.folders()?.into_iter().filter(|name| Task::is_id(name)) {
            match self.load(&task_id) {
                Ok(task) => listing.tasks.push(Arc::new(task)),
                Err(LoadError::Store(error)) => return Err(error),
                Err(error) => {
                    listing.broken.insert(task_id, error.to_string());
                }
            }
        }
        Ok(listing)
    }

    /// `task_id`, when it is spelt as task folders are; else no task. A disk that ignores case, the Mac's, opens
    /// `t-0001` as T-0001's folder, so a lookup under another spelling would read T-0001 under a name it never had.
    fn spelt<'a>(&self, task_id: &'a str) -> Result<&'a str, LoadError> {
        if Task::is_id(task_id) {
            Ok(task_id)
        } else {
            Err(self.no_task(task_id))
        }
    }

    /// That `task_id` names no task here.
    fn no_task(&self, task_id: &str) -> LoadError {
        LoadError::NoTask {
            task: task_id.to_owned(),
            place: self.place(),
        }
    }
}
