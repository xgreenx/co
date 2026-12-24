//! What the store's history answers about its files.

use std::fs;

use jiff::Timestamp;

use super::{ReadStore, StoreError};
use crate::task::TaskFile;

impl ReadStore {
    /// When `line` first came into the task's `name`: its first commit on the tasks branch, else the file's last
    /// change, in a store without git or before a commit holds the line.
    pub fn line_added(&self, task_id: &str, name: TaskFile, line: &str) -> Result<Timestamp, StoreError> {
        let path = format!("{task_id}/{name}");
        let unread = |source| StoreError::Time {
            path: path.clone(),
            source,
        };
        if self.git {
            let log = self.run(&["log", "--reverse", "--format=%cI", "-S", line, "--", &path], None)?;
            if let Some(first) = log.lines().next() {
                return first.parse().map_err(unread);
            }
        }
        let file = self.root.join(&path);
        let modified = fs::metadata(&file)
            .and_then(|metadata| metadata.modified())
            .map_err(|source| StoreError::Io { path: file, source })?;
        Timestamp::try_from(modified).map_err(unread)
    }
}
