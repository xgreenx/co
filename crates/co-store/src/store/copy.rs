//! A copy of the store for a trial: its last commit in a repository of its own, which names no other.

use std::{
    fs,
    path::Path,
};

use co_core::IfThere as _;

use super::{
    BRANCH,
    Git,
    ReadStore,
    StoreError,
};

impl ReadStore {
    /// Lays the store's last commit at `to`, a folder that is missing or empty, as the one commit of a repository of
    /// its own on the branch `tasks`. Neither the store's `.git` file nor its lock comes along, and the copy names no
    /// remote, so no git run there reaches the company's tasks. Answers the commit copied.
    pub fn copy(&self, to: &Path) -> Result<String, StoreError> {
        if !self.git {
            return Err(StoreError::NoBranch {
                root: self.root.clone(),
            });
        }
        let io = |source| StoreError::Io {
            path: to.to_path_buf(),
            source,
        };
        let held = fs::read_dir(to).if_there().map_err(io)?;
        if held.is_some_and(|mut entries| entries.next().is_some()) {
            return Err(StoreError::CopyOnto {
                path: to.to_path_buf(),
            });
        }
        fs::create_dir_all(to).map_err(io)?;
        let head = self
            .git_in(&self.root)
            .run(&["rev-parse", "HEAD"], None)?
            .trim()
            .to_owned();
        let source = self.root.to_string_lossy();
        let copy = Git::new(&*self.process, to);
        copy.run(&["init", "-q", "-b", BRANCH], None)?;
        copy.run(
            &["fetch", "-q", "--depth=1", "--no-tags", &source, &head],
            None,
        )?;
        copy.run(&["reset", "-q", "--hard", "FETCH_HEAD"], None)?;
        Ok(head)
    }
}
