//! What the store's history answers about its files.

use std::fs;

use jiff::Timestamp;

use super::{Store, StoreError};
use crate::task::{Task, TaskFile, Tasks};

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
        let file = self.root.join(&path);
        let modified = fs::metadata(&file)
            .and_then(|metadata| metadata.modified())
            .map_err(|source| StoreError::Io { path: file, source })?;
        Timestamp::try_from(modified).map_err(unread)
    }

    /// Each entry of a PR's thread, as its file has it. An entry starts at its own event's heading, looked for after
    /// the one before it, so a `## ` line inside a text starts none. A write lands the file before the event, so each
    /// event of the task has its entry; one whose heading the file lacks is the heading alone.
    pub fn entries(&self, task: &Task, url: &str) -> Result<Vec<String>, StoreError> {
        let text = match Task::thread_path(url) {
            Some(path) => self.text_at(&format!("{}/{path}", task.id))?,
            None => String::new(),
        };
        let mut rest = text.as_str();
        let (mut entries, mut last) = (vec![String::new()], 0);
        for entry in task.thread(url) {
            let heading = task.heading(&entry);
            if let Some((before, after)) = rest.split_once(&format!("\n{heading}\n")) {
                entries[last].push_str(before);
                rest = after;
                last = entries.len();
            }
            entries.push(format!("{heading}\n"));
        }
        entries[last].push_str(rest);
        Ok(entries
            .into_iter()
            .skip(1)
            .map(|entry| entry.trim().to_owned())
            .collect())
    }
}
