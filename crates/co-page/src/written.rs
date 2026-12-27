//! When each line of the plans was last written: read from the store's history once for each plan, and kept from then
//! on.

use std::{
    collections::{
        BTreeMap,
        HashMap,
    },
    sync::{
        Arc,
        Mutex,
    },
    thread,
};

use co_core::{
    FileStamp,
    TaskId,
    Whole as _,
};
use co_github::Beside as _;
use co_store::{
    store::{
        ReadStore,
        StoreError,
    },
    task::TaskFile,
};
use jiff::Timestamp;

/// When each line of a plan was last written, by the line, trimmed.
type Lines = Arc<BTreeMap<String, Timestamp>>;

/// How many plans are read from the history side by side.
const BESIDE: usize = 8;

/// The lines of each plan that was asked for, with how its file stood then.
#[derive(Default)]
pub struct Written(Mutex<HashMap<TaskId, (FileStamp, Lines)>>);

impl Written {
    /// Reads the plans of `tasks` that nobody asked for yet, side by side.
    pub(crate) fn begin(&self, store: &ReadStore, tasks: &[&TaskId]) {
        let known = self.0.lock().whole();
        let new: Vec<&TaskId> = tasks
            .iter()
            .copied()
            .filter(|task| !known.contains_key(*task))
            .collect();
        drop(known);
        thread::scope(|scope| {
            for some in new.chunks(new.len().div_ceil(BESIDE).max(1)) {
                scope.beside(move || {
                    some.iter().for_each(|task| drop(self.lines(store, task)))
                });
            }
        });
    }

    /// The lines of the plan of `task`; none of them where the store cannot tell.
    pub(crate) fn lines(&self, store: &ReadStore, task: &TaskId) -> Lines {
        self.read(store, task)
            .inspect_err(|error| tracing::warn!(%task, %error, "co-page: nobody knows when the plan was written"))
            .unwrap_or_default()
    }

    fn read(&self, store: &ReadStore, task: &TaskId) -> Result<Lines, StoreError> {
        let path = store
            .root()
            .join(task.as_str())
            .join(TaskFile::Plan.to_string());
        // Before the lines, so that a write between the two is read at the next ask.
        let stamp =
            FileStamp::of(&path).map_err(|source| StoreError::Io { path, source })?;
        let Some(stamp) = stamp else {
            return Ok(Lines::default());
        };
        let known = self.0.lock().whole().get(task).cloned();
        let lines = match known {
            Some((at, lines)) if at == stamp => return Ok(lines),
            Some((_, lines)) => {
                store.lines_since(task.as_str(), TaskFile::Plan, &lines)?
            }
            None => store.lines_written(task.as_str(), TaskFile::Plan)?,
        };
        let lines = Arc::new(lines);
        self.0
            .lock()
            .whole()
            .insert(task.clone(), (stamp, lines.clone()));
        Ok(lines)
    }
}
