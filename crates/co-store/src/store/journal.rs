//! The store's journal of writes: each write adds the folders it changed once it landed, a task's by its id, and so does
//! the commit of people's own edits. A reader that keeps the tasks reads again only those named since its last look, and
//! one that waits for any change hears each write as the file grows. It lives in the store's own git folder,
//! out of every commit, or in the root of a store with no git; past [`JOURNAL_LIMIT`] bytes the next write starts it
//! anew, and each reader then reads every log once.

use std::collections::BTreeSet;
use std::fs;
use std::io::{self, Read as _, Seek as _, SeekFrom};
use std::os::unix::fs::MetadataExt;
use std::path::PathBuf;

use co_core::IfThere as _;

use super::files::OnDisk;
use super::{Store, StoreError};
use crate::task::Task;

/// The journal's file.
pub const JOURNAL: &str = "co-written";
/// The journal's size past which the next write starts it anew.
pub const JOURNAL_LIMIT: u64 = 1024 * 1024;

/// Where a reader stands in the journal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JournalPlace {
    /// There was no journal.
    Missing,
    /// The journal's file, read to `offset`.
    At {
        /// Its device.
        device: u64,
        /// Its inode.
        inode: u64,
        /// The bytes read.
        offset: u64,
    },
}

/// What the journal names as written since a reader's place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Journaled {
    /// No task.
    Nothing,
    /// These tasks, by id: a file of each was written.
    Tasks(BTreeSet<String>),
    /// Any task: the reader read no journal before, or another one than the store holds now.
    Any,
}

impl Store {
    /// What the journal names as written since `place`, the reader's last place, none before its first read; and the
    /// reader's place after. A line a write is still appending waits for the next read.
    pub fn journaled(&self, place: Option<JournalPlace>) -> Result<(Journaled, JournalPlace), StoreError> {
        let opened = match self.journal()? {
            Some(path) => match OnDisk(&path).open() {
                Ok(file) => file.map(|file| (path, file)),
                Err(source) => return Err(StoreError::Io { path, source }),
            },
            None => None,
        };
        let Some((path, mut file)) = opened else {
            let journaled = match place {
                Some(JournalPlace::Missing) => Journaled::Nothing,
                _ => Journaled::Any,
            };
            return Ok((journaled, JournalPlace::Missing));
        };
        let io = |source: io::Error| StoreError::Io {
            path: path.clone(),
            source,
        };
        let info = file.metadata().map_err(io)?;
        let (device, inode, length) = (info.dev(), info.ino(), info.len());
        let offset = match place {
            Some(JournalPlace::At {
                device: read_device,
                inode: read_inode,
                offset,
            }) if (read_device, read_inode) == (device, inode) && offset <= length => offset,
            _ => {
                let place = JournalPlace::At {
                    device,
                    inode,
                    offset: length,
                };
                return Ok((Journaled::Any, place));
            }
        };
        file.seek(SeekFrom::Start(offset)).map_err(io)?;
        let mut read = Vec::new();
        file.take(length - offset).read_to_end(&mut read).map_err(io)?;
        let whole = read.iter().rposition(|byte| *byte == b'\n').map_or(0, |end| end + 1);
        let tasks: BTreeSet<String> = read[..whole]
            .split(|byte| *byte == b'\n')
            .filter_map(|line| std::str::from_utf8(line).ok())
            .filter(|id| Task::is_id(id))
            .map(str::to_owned)
            .collect();
        let journaled = match tasks.is_empty() {
            true => Journaled::Nothing,
            false => Journaled::Tasks(tasks),
        };
        let place = JournalPlace::At {
            device,
            inode,
            offset: offset + whole as u64,
        };
        Ok((journaled, place))
    }

    /// The store's folder that holds `path`, a task's by its id; none for a file in the store's root.
    pub(crate) fn folder_of(path: &str) -> Option<&str> {
        path.split_once('/').map(|(folder, _)| folder)
    }

    /// Names `folders`, which a commit changed, in the journal. A journal that takes no line leaves the commit as it
    /// is, and its readers behind until their next whole read.
    pub(crate) fn journal_folders(&self, folders: &BTreeSet<String>) {
        if let Err(error) = self.append_journal(folders) {
            tracing::warn!(%error, "the journal misses a write's folders: a reader that keeps the tasks reads them at its next whole read");
        }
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
        let file = OnDisk(&path);
        let landed = match full {
            true => file.replace(lines.as_bytes()),
            false => file.append(lines.as_bytes()),
        };
        landed.map_err(|source| StoreError::Io { path, source })
    }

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
