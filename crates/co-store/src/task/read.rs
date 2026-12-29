//! Task folders to read: the store on disk, a write in progress, or one commit of the store's branch.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    path::PathBuf,
    sync::Arc,
};

use co_core::{
    ChangeOpened,
    Event,
    EventError,
    NamesChange,
    Refuses,
    Repo,
    Sha,
    Subject,
    UnreadFiles,
    json_lines,
};
use thiserror::Error;

use super::{
    Task,
    TaskError,
    TaskFile,
};
use crate::{
    order::{
        OrderError,
        Orders,
    },
    plan::Plan,
    steps::{
        RowSteps,
        StepsError,
    },
    store::{
        CURRENT,
        StoreError,
    },
};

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
    /// The intake's template has no place for a new task's goal, which the task would lose.
    #[error("{} holds no $goal, so a new task would lose its goal: add `- **Goal**: $goal` to it", .template.display())]
    Goalless {
        /// The intake's template.
        template: PathBuf,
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

    /// Whether `member` wrote a part of `pr`, by a row of any of them.
    pub fn has_written(&self, pr: &impl NamesChange, member: &str) -> bool {
        self.iter().any(|task| task.has_written(pr, member))
    }

    /// Whether any of them asks the owner about each of its merges.
    pub fn asks_owner(&self) -> bool {
        self.iter().any(|task| !task.merges_without_owner())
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

    /// The files of `change` that its merge at `head` waits for no lint at, with these lints.
    pub fn lints_passed(&self, change: &impl NamesChange, head: &Sha) -> UnreadFiles {
        let task = self.task_of(&change.subject());
        let passed = task.and_then(|task| task.lints_passed.get(change));
        passed.map(|passed| passed.at(head)).unwrap_or_default()
    }

    /// The open change of the branch `branch` of `repo`, with the open task that holds it; none where there is none.
    pub fn opened_on(&self, repo: &Repo, branch: &str) -> Option<(&Task, &ChangeOpened)> {
        let mut open = self.iter().filter(|task| task.open());
        open.find_map(|task| Some((task, task.opened_on(repo, branch)?)))
    }
}

/// A file of a task's log with its lines.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LogFile {
    /// Its path.
    pub path: String,
    /// Its bytes.
    pub data: Vec<u8>,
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

    /// The names of the closed parts of a task's log, `events-0001.jsonl`, oldest first.
    fn parts(&self, task_id: &str) -> Result<Vec<String>, StoreError>;

    /// The files of a task's log, whose lines one after another are the whole log: its closed parts, then
    /// `events.jsonl`; none where the task has no log. `events.jsonl` is read first. A cut writes a part before it takes
    /// those lines out of `events.jsonl`: until then the one that begins with the other holds the lines of both, and it
    /// alone counts.
    fn log(&self, task_id: &str) -> Result<Vec<LogFile>, StoreError> {
        let path = format!("{task_id}/{CURRENT}");
        let Some(data) = self.read(&path)? else {
            return Ok(Vec::new());
        };
        let mut files = Vec::new();
        for name in self.parts(task_id)? {
            let path = format!("{task_id}/{name}");
            let data = self
                .read(&path)?
                .ok_or_else(|| StoreError::NoPart { path: path.clone() })?;
            files.push(LogFile { path, data });
        }
        if files
            .last()
            .is_some_and(|part| data.starts_with(&part.data))
        {
            files.pop();
        }
        if !files
            .last()
            .is_some_and(|part| part.data.starts_with(&data))
        {
            files.push(LogFile { path, data });
        }
        Ok(files)
    }

    /// Whether the tasks hold a file spelt `path`.
    fn listed(&self, path: &str) -> Result<bool, StoreError> {
        Ok(self.read(path)?.is_some())
    }

    /// The text of `file` in a task's folder, empty when it is missing.
    fn text(&self, task_id: &str, file: TaskFile) -> Result<String, StoreError> {
        self.text_at(&format!("{task_id}/{file}"))
    }

    /// A task's plan, with no rows where the file is missing.
    fn plan(&self, task_id: &str) -> Result<Arc<Plan>, StoreError> {
        Ok(Arc::new(Plan::from(
            self.text(task_id, TaskFile::Plan)?.as_str(),
        )))
    }

    /// The steps of a task's rows with the marks of its members alone, without a last line cut short; none where the file
    /// is missing.
    fn steps(&self, task_id: &str) -> Result<Arc<RowSteps>, StepsError> {
        RowSteps::read(self, task_id).map(Arc::new)
    }

    /// The orders that work is offered in.
    fn orders(&self) -> Result<Arc<Orders>, OrderError> {
        Orders::read(self).map(Arc::new)
    }

    /// The text of the file spelt `path`, empty when it is missing.
    fn text_at(&self, path: &str) -> Result<String, StoreError> {
        let data = self.read(path)?.unwrap_or_default();
        Ok(String::from_utf8_lossy(&data).into_owned())
    }

    /// A task log's events, a line cut short at its end, as a write cut off leaves it, among them.
    fn events(&self, task_id: &str) -> Result<Vec<Arc<Event>>, LoadError> {
        self.events_of(self.log(self.spelt(task_id)?)?)
    }

    /// The events of `files`, one file's after another's.
    fn events_of(&self, files: Vec<LogFile>) -> Result<Vec<Arc<Event>>, LoadError> {
        let mut events = Vec::new();
        for LogFile { path, data } in files {
            events.extend(self.events_in(path, &data)?);
        }
        Ok(events)
    }

    /// The events `data`, the log at `path`, holds.
    fn events_in(&self, path: String, data: &[u8]) -> Result<Vec<Arc<Event>>, LoadError> {
        let text = String::from_utf8_lossy(data);
        let mut events = Vec::new();
        for (line, text) in (1..).zip(json_lines(&text)) {
            match Event::from_json(text) {
                Ok(event) => events.extend(event.map(Arc::new)),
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
        self.load_log(task_id)
    }

    /// The same, by a read of the whole log.
    fn load_log(&self, task_id: &str) -> Result<Task, LoadError> {
        let files = self.log(self.spelt(task_id)?)?;
        if files.is_empty() {
            return Err(self.no_task(task_id));
        }
        self.fold(task_id, self.events_of(files)?)
    }

    /// The task to look at alone. A store that keeps its tasks shares the one that it has, a last line cut short left out,
    /// and reads no log that did not change.
    fn shared(&self, task_id: &str) -> Result<Arc<Task>, LoadError> {
        self.load(task_id).map(Arc::new)
    }

    /// The task that `events`, the log of `task_id`, fold to.
    fn fold(&self, task_id: &str, events: Vec<Arc<Event>>) -> Result<Task, LoadError> {
        Task::fold(task_id, events).map_err(|source| self.unfolded(task_id, source))
    }

    /// `task` with `events`, the next ones of its log.
    fn grown(&self, task: Task, events: Vec<Arc<Event>>) -> Result<Task, LoadError> {
        let id = task.id.clone();
        task.grown(events)
            .map_err(|source| self.unfolded(&id, source))
    }

    /// That the log of `task_id` folds to no task.
    fn unfolded(&self, task_id: &str, source: TaskError) -> LoadError {
        LoadError::Fold {
            place: self.place(),
            path: format!("{task_id}/{CURRENT}"),
            source,
        }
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
        Task::tell_writers(&mut listing.tasks);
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
