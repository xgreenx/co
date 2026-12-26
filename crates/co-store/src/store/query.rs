//! What the store's history answers about its files.

use std::{
    collections::BTreeMap,
    fs,
};

use co_core::{
    RunError,
    Whole as _,
};
use jiff::Timestamp;

use super::{
    ReadStore,
    StoreError,
};
use crate::task::{
    TaskFile,
    Tasks as _,
};

/// How many lines a store knows the first commit of; at one more it forgets them all and asks git anew.
const LINES_KEPT: usize = 1_000;

impl ReadStore {
    /// When `line` first came into the task's `name`: its first commit on the tasks branch, else the file's last
    /// change, in a store without git or before a commit holds the line.
    pub fn line_added(
        &self,
        task_id: &str,
        name: TaskFile,
        line: &str,
    ) -> Result<Timestamp, StoreError> {
        let path = format!("{task_id}/{name}");
        let unread = |source| StoreError::Time {
            path: path.clone(),
            source,
        };
        if self.git {
            let asked = (path.clone(), line.to_owned());
            if let Some(added) = self.lines_added.lock().whole().get(&asked) {
                return Ok(*added);
            }
            let log = self.run(
                &["log", "--reverse", "--format=%cI", "-S", line, "--", &path],
                None,
            )?;
            if let Some(first) = log.lines().next() {
                let added = first.parse().map_err(unread)?;
                let mut kept = self.lines_added.lock().whole();
                if kept.len() >= LINES_KEPT {
                    kept.clear();
                }
                kept.insert(asked, added);
                return Ok(added);
            }
        }
        self.changed(&path)
    }

    /// When each line of the task's `name`, trimmed, was last written: by the last commit that wrote it, or by
    /// the file's last change before a commit holds the line. A store without git knows of none.
    pub fn lines_written(
        &self,
        task_id: &str,
        name: TaskFile,
    ) -> Result<BTreeMap<String, Timestamp>, StoreError> {
        if !self.git {
            return Ok(BTreeMap::new());
        }
        let path = format!("{task_id}/{name}");
        let changed = self.changed(&path)?;
        let mut lines = BTreeMap::new();
        let mut written = changed;
        let blamed = match self.run(&["blame", "--line-porcelain", "--", &path], None) {
            Ok(blamed) => blamed,
            // git blames no file that its last commit does not hold.
            Err(RunError::Failed { .. })
                if self
                    .run(&["ls-tree", "HEAD", "--", &path], None)?
                    .is_empty() =>
            {
                return self.lines_since(task_id, name, &lines);
            }
            Err(error) => return Err(error.into()),
        };
        // Each line comes with its commit and that commit's words before it, the line itself behind a tab.
        for said in blamed.lines() {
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

    /// The lines of the task's `name` as they are now, once those of an earlier look are `known`: a line that is not among
    /// them was written since, by the file's last change at the latest. It asks no git.
    pub fn lines_since(
        &self,
        task_id: &str,
        name: TaskFile,
        known: &BTreeMap<String, Timestamp>,
    ) -> Result<BTreeMap<String, Timestamp>, StoreError> {
        if !self.git {
            return Ok(BTreeMap::new());
        }
        let text = self.text(task_id, name)?;
        let changed = self.changed(&format!("{task_id}/{name}"))?;
        let lines = text.lines().map(str::trim);
        Ok(lines
            .map(|line| (line.to_owned(), known.get(line).copied().unwrap_or(changed)))
            .collect())
    }

    /// When the file at `path` in the store last changed.
    fn changed(&self, path: &str) -> Result<Timestamp, StoreError> {
        self.see(path)?;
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
