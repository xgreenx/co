//! Every task of the store, kept from one ask to the next: a log is read again once its file changed.

use std::{
    collections::BTreeMap,
    hash::{
        DefaultHasher,
        Hasher as _,
    },
    sync::Arc,
};

use co_core::{
    ChangeName,
    FileStamp,
    NamesChange as _,
    PullRequestRef,
    Subject,
    TaskId,
};
use thiserror::Error;

use crate::{
    raised::TaskQuestions,
    store::{
        ReadStore,
        StoreError,
    },
    task::{
        Listing,
        LoadError,
        Task,
    },
};

/// More than one open task holds the subject.
#[derive(Debug, Error)]
#[error("{subject} is held by more than one open task: {}", tasks.join(", "))]
pub struct Shared {
    /// The PR link or subject.
    pub subject: Subject,
    /// The open tasks holding it.
    pub tasks: Vec<String>,
}

/// A change that neither merged nor closed, by the task it belongs to.
#[derive(Clone, Copy, Debug)]
pub struct Unsettled<'i> {
    /// The name by which its task links it.
    pub change: &'i ChangeName,
    /// The task, shared with the index.
    pub task: &'i Arc<Task>,
    /// The member who linked it.
    pub author: &'i str,
}

impl<'i> Unsettled<'i> {
    /// The pull request that it is or that shows it.
    pub fn pr(&self) -> Option<&'i PullRequestRef> {
        self.task.shown_by(self.change)
    }

    /// Whether an open blocker or blocking question of its task links it.
    pub fn is_blocked(&self, questions: &TaskQuestions) -> bool {
        self.pr().is_some_and(|pr| questions.blocks(self.task, pr))
    }
}

/// The closed parts of a task's log, which never change, and what of the open one the task holds.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Closed {
    /// Their names, oldest first, but for one that a cut under way has written.
    pub(crate) parts: Vec<String>,
    /// How many of the task's events they hold: its first ones.
    pub(crate) events: usize,
    /// The open part as it was read; none where its last line had no end.
    pub(crate) open: Option<Lines>,
}

/// Whole lines at the start of a log's open part.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Lines {
    bytes: usize,
    digest: u64,
}

impl Lines {
    /// Those of `data`; none where its last line has no end.
    pub(crate) fn of(data: &[u8]) -> Option<Lines> {
        let whole = data.last().is_none_or(|byte| *byte == b'\n');
        whole.then(|| Lines {
            bytes: data.len(),
            digest: Self::digest(data),
        })
    }

    /// What `data` holds after these lines; none where it does not begin with them.
    pub(crate) fn rest<'d>(&self, data: &'d [u8]) -> Option<&'d [u8]> {
        let (read, rest) = data.split_at_checked(self.bytes)?;
        (Self::digest(read) == self.digest).then_some(rest)
    }

    fn digest(data: &[u8]) -> u64 {
        let mut hasher = DefaultHasher::new();
        hasher.write(data);
        hasher.finish()
    }
}

/// Every task that loads, by id, and why each one that does not load does not.
#[derive(Clone, Debug, Default)]
pub struct Index {
    tasks: BTreeMap<String, Arc<Task>>,
    broken: BTreeMap<String, String>,
    /// How each task's log stood just before it was read.
    stamps: BTreeMap<String, FileStamp>,
    /// What of each task's log is closed.
    closed: BTreeMap<String, Closed>,
}

impl Index {
    /// Brings `index` to what `store` holds now, by a look at each log's stamp: one that changed is folded again, and
    /// one that is gone is dropped. Whoever holds the index from before keeps it as it was, and shares each task that
    /// did not change. The closed parts of a log are read once. A log that cannot be read is an error, at the next look
    /// too.
    pub(crate) fn follow(
        index: &mut Arc<Index>,
        store: &ReadStore,
    ) -> Result<(), StoreError> {
        let stamps = store.stamps()?;
        if stamps == index.stamps {
            return Ok(());
        }
        let index = Arc::make_mut(index);
        index.tasks.retain(|id, _| stamps.contains_key(id));
        index.broken.retain(|id, _| stamps.contains_key(id));
        index.stamps.retain(|id, _| stamps.contains_key(id));
        index.closed.retain(|id, _| stamps.contains_key(id));
        for (id, stamp) in stamps {
            if index.stamps.get(&id) != Some(&stamp) {
                index.renew(id, stamp, store)?;
            }
        }
        Task::tell_writers(index.tasks.values_mut());
        Ok(())
    }

    /// The task `id` as `store` holds it now, by a look at the stamp of its log alone; none where there is no log, or one
    /// that does not load.
    pub(crate) fn follow_one(
        index: &mut Arc<Index>,
        store: &ReadStore,
        id: &str,
    ) -> Result<Option<Arc<Task>>, StoreError> {
        let Some(stamp) = store.stamp(id)? else {
            return Ok(None);
        };
        if index.stamps.get(id) != Some(&stamp) {
            let index = Arc::make_mut(index);
            index.renew(id.to_owned(), stamp, store)?;
            Task::tell_writers(index.tasks.values_mut());
        }
        Ok(index.tasks.get(id).map(Arc::clone))
    }

    /// Whether it read the log of the task `id` before.
    pub(crate) fn follows(&self, id: &str) -> bool {
        self.stamps.contains_key(id)
    }

    /// The task `id`; none where its log does not load, or ends in a line without its end.
    pub(crate) fn whole(&self, id: &str) -> Option<Arc<Task>> {
        self.closed.get(id)?.open?;
        self.tasks.get(id).map(Arc::clone)
    }

    /// Reads the task `id`, whose log stood as `stamp` says just before.
    fn renew(
        &mut self,
        id: String,
        stamp: FileStamp,
        store: &ReadStore,
    ) -> Result<(), StoreError> {
        self.broken.remove(&id);
        self.stamps.remove(&id);
        let before = self.tasks.remove(&id).zip(self.closed.remove(&id));
        match store.kept(&id, before) {
            Ok((task, closed)) => {
                self.tasks.insert(id.clone(), Arc::new(task));
                self.closed.insert(id.clone(), closed);
            }
            Err(LoadError::Store(error)) => return Err(error),
            Err(error) => {
                self.broken.insert(id.clone(), error.to_string());
            }
        }
        self.stamps.insert(id, stamp);
        Ok(())
    }

    /// Every task that loads, in id order.
    pub fn tasks(&self) -> impl Iterator<Item = &Task> {
        self.tasks.values().map(|task| &**task)
    }

    /// The same, each shared with the index, for a reader that lets the index go first.
    pub fn shared(&self) -> Vec<Arc<Task>> {
        self.tasks.values().map(Arc::clone).collect()
    }

    /// `task`, one of this index, shared with it.
    pub fn share(&self, task: &Task) -> Option<Arc<Task>> {
        self.tasks.get(&task.id).map(Arc::clone)
    }

    /// The task `id`; none where there is none or its log does not load.
    pub fn task(&self, id: &TaskId) -> Option<&Task> {
        self.tasks.get(id.as_str()).map(|task| &**task)
    }

    /// Every task that loads, shared, and why each other one does not load.
    pub(crate) fn listing(&self) -> Listing {
        Listing {
            tasks: self.tasks.values().map(Arc::clone).collect(),
            broken: self.broken.clone(),
        }
    }

    /// The id of each task.
    pub fn ids(&self) -> Vec<TaskId> {
        self.tasks()
            .filter_map(|task| task.id.parse().ok())
            .collect()
    }

    /// Each task whose log does not load, with why.
    pub fn broken(&self) -> &BTreeMap<String, String> {
        &self.broken
    }

    /// The open tasks, in id order.
    pub fn open(&self) -> impl Iterator<Item = &Task> {
        self.tasks().filter(|task| task.open())
    }

    /// Each change that neither merged nor closed, once, by the task it belongs to; none that two open tasks hold.
    pub fn unsettled(&self) -> impl Iterator<Item = Unsettled<'_>> {
        self.linked(|task, change| !task.settled.contains_key(change))
    }

    /// The same, and each coworker's that did while its review goes on: those that reviewers are called to. None of a task that
    /// was stopped, whose review is called off.
    pub fn to_review(&self) -> impl Iterator<Item = Unsettled<'_>> {
        self.linked(|task, change| !task.is_stopped() && task.is_reviewed_on(change))
    }

    /// Each change that `takes` takes of the task it belongs to, once; none that two open tasks hold.
    fn linked(
        &self,
        takes: impl Fn(&Task, &ChangeName) -> bool + Copy,
    ) -> impl Iterator<Item = Unsettled<'_>> {
        let linked = self.tasks.values().flat_map(move |task| {
            let links = task
                .prs
                .iter()
                .filter(move |(change, _)| takes(task, change));
            links.map(move |(change, by)| Unsettled {
                change,
                task,
                author: task.member_id(by),
            })
        });
        linked.filter(|one| {
            let owner = self.task_of(&one.change.subject()).ok().flatten();
            owner.is_some_and(|owner| owner.id == one.task.id)
        })
    }

    /// The task that links a PR or holds verdicts on `subject`: the open one, else the one that closed last, since a PR only
    /// closed tasks hold may link to a new task. Two open tasks holding it refuse.
    pub fn task_of(&self, subject: &Subject) -> Result<Option<&Task>, Shared> {
        let holding: Vec<&Task> =
            self.tasks().filter(|task| task.holds(subject)).collect();
        let open: Vec<&Task> =
            holding.iter().copied().filter(|task| task.open()).collect();
        match open.as_slice() {
            [] => Ok(Task::last_closed(holding)),
            [task] => Ok(Some(task)),
            _ => Err(Shared {
                subject: subject.clone(),
                tasks: open.iter().map(|task| task.id.clone()).collect(),
            }),
        }
    }
}
