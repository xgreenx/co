//! When each line of the plans was last written, kept while a plan's file stays as it is.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};

use co_core::{FileStamp, TaskId, Whole as _};
use co_store::store::{Store, StoreError};
use co_store::task::TaskFile;
use jiff::Timestamp;

/// When each line of a plan was last written, by the line, trimmed.
type Lines = Arc<BTreeMap<String, Timestamp>>;

/// The lines of each plan that was asked for, with how its file stood then.
#[derive(Default)]
pub struct Written(Mutex<HashMap<TaskId, (FileStamp, Lines)>>);

impl Written {
    /// The lines of the plan of `task`; none of them where the store cannot tell.
    pub(crate) fn lines(&self, store: &Store, task: &TaskId) -> Lines {
        self.read(store, task)
            .inspect_err(|error| tracing::warn!(%task, %error, "co-page: nobody knows when the plan was written"))
            .unwrap_or_default()
    }

    fn read(&self, store: &Store, task: &TaskId) -> Result<Lines, StoreError> {
        let path = store.root().join(task.as_str()).join(TaskFile::Plan.to_string());
        // Before the lines, so that a write between the two is read at the next ask.
        let stamp = FileStamp::of(&path).map_err(|source| StoreError::Io { path, source })?;
        let Some(stamp) = stamp else {
            return Ok(Lines::default());
        };
        let known = self.0.lock().whole().get(task).cloned();
        if let Some((_, lines)) = known.filter(|(at, _)| *at == stamp) {
            return Ok(lines);
        }
        let lines = Arc::new(store.lines_written(task.as_str(), TaskFile::Plan)?);
        self.0.lock().whole().insert(task.clone(), (stamp, lines.clone()));
        Ok(lines)
    }
}
