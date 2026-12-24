//! What the store's history answers about its files.

use std::collections::BTreeMap;
use std::fs;

use jiff::Timestamp;

use super::{Store, StoreError};
use crate::task::TaskFile;

impl Store {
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
        self.changed(&path)
    }

    /// When each line of the task's `name`, trimmed, was last written: by the last commit that wrote it, or by
    /// the file's last change before a commit holds the line. A store without git knows of none.
    pub fn lines_written(&self, task_id: &str, name: TaskFile) -> Result<BTreeMap<String, Timestamp>, StoreError> {
        if !self.git {
            return Ok(BTreeMap::new());
        }
        let path = format!("{task_id}/{name}");
        let changed = self.changed(&path)?;
        let mut lines = BTreeMap::new();
        let mut written = changed;
        // Each line comes with its commit and that commit's words before it, the line itself behind a tab.
        for said in self.run(&["blame", "--line-porcelain", "--", &path], None)?.lines() {
            if let Some(line) = said.strip_prefix('\t') {
                lines.insert(line.trim().to_owned(), written.min(changed));
            } else if let Some(seconds) = said.strip_prefix("committer-time ") {
                written = seconds
                    .parse()
                    .ok()
                    .and_then(|s| Timestamp::from_second(s).ok())
                    .unwrap_or(changed);
            }
        }
        Ok(lines)
    }

    /// When the file at `path` in the store last changed.
    fn changed(&self, path: &str) -> Result<Timestamp, StoreError> {
        let file = self.root.join(path);
        let modified = fs::metadata(&file)
            .and_then(|metadata| metadata.modified())
            .map_err(|source| StoreError::Io { path: file, source })?;
        Timestamp::try_from(modified).map_err(|source| StoreError::Time {
            path: path.to_owned(),
            source,
        })
    }
}
