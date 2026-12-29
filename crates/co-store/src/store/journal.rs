//! The store's journal of writes: each write adds the folders it changed once it landed, a task's by its id, and so does
//! the commit of people's own edits and a write taken back. A reader that keeps what it read reads again once the file
//! changed, and one that waits for any change hears each write as the file grows. It lives in the store's own git
//! folder, out of every commit, or in the root of a store with no git; past [`JOURNAL_LIMIT`] bytes the next write
//! starts it anew. A journal that takes no line is taken away, and there is none until the next write.

use std::{
    collections::BTreeSet,
    fs,
    path::{
        Path,
        PathBuf,
    },
};

use co_core::{
    FileStamp,
    IfThere as _,
};

use super::{
    ReadStore,
    Store,
    StoreError,
    files::OnDisk,
};

/// The journal's file.
pub const JOURNAL: &str = "co-written";
/// The journal's size past which the next write starts it anew.
pub const JOURNAL_LIMIT: u64 = 1024 * 1024;

impl ReadStore {
    /// How the journal stands, which every write changes; none before the first, and none after a write that it did not take.
    pub fn written(&self) -> Result<Option<FileStamp>, StoreError> {
        let Some(path) = self.journal()? else {
            return Ok(None);
        };
        FileStamp::of(&path).map_err(|source| StoreError::Io { path, source })
    }
}

impl Store {
    /// The store's folder that holds `path`, a task's by its id; none for a file in the store's root.
    pub(crate) fn folder_of(path: &str) -> Option<&str> {
        path.split_once('/').map(|(folder, _)| folder)
    }

    /// Names `folders`, which a commit changed, in the journal. One that takes no line leaves the commit as it is and
    /// goes: without a journal every look reads the store, until the next write starts it anew.
    pub(crate) fn journal_folders(&self, folders: &BTreeSet<String>) {
        let Err(error) = self.append_journal(folders) else {
            return;
        };
        tracing::warn!(%error, "the journal misses a write and is taken away: each look reads the tasks until the next one");
        if let Err(error) = self.drop_journal() {
            tracing::warn!(%error, "the journal stays: a reader that keeps the tasks reads them again after the next write");
        }
    }

    fn drop_journal(&self) -> Result<(), StoreError> {
        let Some(path) = self.journal()? else {
            return Ok(());
        };
        let gone = fs::remove_file(&path).if_there();
        gone.map_err(|source| StoreError::Io { path, source })?;
        Ok(())
    }

    /// Adds `folders`, one per line, under the store lock; past [`JOURNAL_LIMIT`] bytes they start the journal anew.
    fn append_journal(&self, folders: &BTreeSet<String>) -> Result<(), StoreError> {
        if folders.is_empty() {
            return Ok(());
        }
        let Some(path) = self.journal()? else {
            return Ok(());
        };
        let lines: String = folders.iter().map(|id| format!("{id}\n")).collect();
        let full = fs::metadata(&path).is_ok_and(|info| info.len() >= JOURNAL_LIMIT);
        let (Some(root), Some(name)) = (path.parent(), path.file_name()) else {
            return Ok(());
        };
        let file = OnDisk {
            root,
            path: Path::new(name),
        };
        let landed = match full {
            true => file.replace(lines.as_bytes()),
            false => file.append(lines.as_bytes()),
        };
        landed.map_err(|source| StoreError::Io { path, source })
    }
}

impl ReadStore {
    /// The journal's file, whose every change says that a write landed: in the store's own git folder, none while the
    /// store has no work tree; in the root of a store with no git.
    pub fn journal(&self) -> Result<Option<PathBuf>, StoreError> {
        if !self.git {
            return Ok(Some(self.root.join(JOURNAL)));
        }
        match fs::symlink_metadata(self.root.join(".git")).if_there() {
            Ok(None) => Ok(None),
            _ => Ok(Some(self.git_folder()?.join(JOURNAL))),
        }
    }
}
