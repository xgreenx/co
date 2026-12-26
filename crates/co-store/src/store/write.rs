//! One write of a store: what it adds stays in memory, where its own reads see it, until the write ends; then all of
//! it lands in one commit, or none of it does.

use std::{
    cell::{
        OnceCell,
        RefCell,
    },
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fs,
    sync::Arc,
};

use co_core::{
    FileStamp,
    StoreJson,
};
use indexmap::IndexMap;
use jiff::Timestamp;

use super::{
    CURRENT,
    MESSAGES,
    Store,
    StoreError,
    files::OnDisk,
    handed::Handed,
};
use crate::{
    index::Index,
    log::{
        LogRow,
        TaskRow,
    },
    task::TaskFile,
};

/// How a file stood right before this write first looked at it.
struct Stood {
    /// None for a missing one.
    stamp: Option<FileStamp>,
    /// Whether anything was decided from it; false where the write only adds to it.
    read: bool,
}

/// One write in progress, under the store lock, or outside it to be handed to the daemon. Each method that adds to the
/// store takes it, so nothing writes outside a write, and reads through it see what it added.
pub struct Write<'s> {
    pub(crate) store: &'s Store,
    /// Each file only co writes, as the write first read it; none when it was missing.
    base: RefCell<Vec<(String, Option<Vec<u8>>)>>,
    /// How each file stood that a write outside the lock looked at; none under the lock, where nobody else writes.
    stood: Option<RefCell<BTreeMap<String, Stood>>>,
    /// The task index at this write's first look.
    pub(crate) index: OnceCell<Arc<Index>>,
    /// What the write appends to each file, in the order it first added to it.
    added: Vec<(String, Vec<u8>)>,
    /// Each hand file written whole: its content as the write read it, and the new one.
    replaced: Vec<(String, Option<Vec<u8>>, Vec<u8>)>,
    /// Each task's `status.md` as the write leaves it, by task id.
    pub(crate) status: IndexMap<String, Vec<u8>>,
    /// What each part of the write did, for its commit's subject.
    pub(crate) kinds: Vec<String>,
}

/// What a write that landed leaves for its end.
pub(crate) struct Landed {
    /// The branch's last commit; none where the write stands but git does not tell which that is.
    pub(crate) tip: Option<String>,
    /// The files that it changed.
    pub(crate) paths: Vec<String>,
}

/// What a write changes in a file: its content before and after, none when missing.
pub(crate) type Change = (String, Option<Vec<u8>>, Option<Vec<u8>>);

impl<'s> Write<'s> {
    pub(crate) fn new(store: &'s Store) -> Write<'s> {
        Write {
            store,
            base: RefCell::default(),
            stood: None,
            index: OnceCell::new(),
            added: Vec::new(),
            replaced: Vec::new(),
            status: IndexMap::new(),
            kinds: Vec::new(),
        }
    }

    /// A write of `store` outside its lock.
    pub(crate) fn outside(store: &'s Store) -> Write<'s> {
        Write {
            stood: Some(RefCell::default()),
            ..Write::new(store)
        }
    }

    /// Keeps how `path` stands before a look at it, the first time; `read` where something is decided from it.
    pub(crate) fn look(&self, path: &str, read: bool) -> Result<(), StoreError> {
        let Some(stood) = &self.stood else {
            return Ok(());
        };
        if let Some(kept) = stood.borrow_mut().get_mut(path) {
            kept.read |= read;
            return Ok(());
        }
        let stamp = self.store.stands(path)?;
        stood
            .borrow_mut()
            .insert(path.to_owned(), Stood { stamp, read });
        Ok(())
    }

    /// Whether each file that this write was decided from still stands as it did.
    pub(crate) fn holds(&self) -> Result<bool, StoreError> {
        let Some(stood) = &self.stood else {
            return Ok(true);
        };
        for (path, kept) in stood.borrow().iter().filter(|(_, kept)| kept.read) {
            if self.store.stands(path)? != kept.stamp {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// This write as data; none where a text of it is no UTF-8, or it leaves a `status.md`, which the daemon's own
    /// publisher does.
    pub(crate) fn handed(self) -> Option<Handed> {
        if !self.status.is_empty() {
            return None;
        }
        let text = |data: Vec<u8>| String::from_utf8(data).ok();
        let read = self.stood.map(RefCell::into_inner).unwrap_or_default();
        Some(Handed {
            read: read
                .into_iter()
                .filter(|(_, kept)| kept.read)
                .map(|(path, kept)| (path, kept.stamp))
                .collect(),
            added: self
                .added
                .into_iter()
                .map(|(path, data)| Some((path, text(data)?)))
                .collect::<Option<_>>()?,
            replaced: self
                .replaced
                .into_iter()
                .map(|(path, _, data)| Some((path, text(data)?)))
                .collect::<Option<_>>()?,
            kinds: self.kinds,
        })
    }

    /// Writes `path`, a hand file, whole.
    pub(crate) fn put(&mut self, path: &str, text: &str) -> Result<(), StoreError> {
        let old = self.store.disk(path)?;
        self.replaced
            .push((path.to_owned(), old, text.as_bytes().to_vec()));
        Ok(())
    }

    /// Now, as the store's clock tells it for each event.
    pub fn now(&self) -> Timestamp {
        self.store.now()
    }

    /// A file as this write has it: as it first read it, with what it added.
    pub fn read(&self, path: &str) -> Result<Option<Vec<u8>>, StoreError> {
        if let Some((_, _, new)) = self.replaced.iter().find(|(p, ..)| p == path) {
            return Ok(Some(new.clone()));
        }
        self.look(path, true)?;
        let before = self.before(path)?;
        Ok(match (before, self.added(path)) {
            (before, None) => before,
            (before, Some(added)) => {
                Some([before.unwrap_or_default().as_slice(), added].concat())
            }
        })
    }

    /// `folder`'s log as this write has it, after the message log's older files.
    pub fn read_log(&self, folder: &str) -> Result<String, StoreError> {
        self.store.read_log_through(folder, |path| self.read(path))
    }

    /// Appends `rows` to their log; `kind` names the part in the commit. No row, no part.
    pub fn add_rows<R: LogRow>(
        &mut self,
        rows: &[R],
        kind: &str,
    ) -> Result<(), StoreError> {
        let lines = rows.iter().map(R::line).collect::<Result<Vec<_>, _>>();
        let lines = lines.map_err(|source| StoreError::Unwritten {
            folder: R::FOLDER,
            source,
        })?;
        self.append_lines(R::FOLDER, &lines, kind)
    }

    /// Appends `rows` to their file in the folder of `task_id`, whose log must exist; `kind` names the part in the
    /// commit. No row, no part.
    pub fn add_task_rows<R: TaskRow>(
        &mut self,
        task_id: &str,
        rows: &[R],
        kind: &str,
    ) -> Result<(), StoreError> {
        self.task_exists(task_id)?;
        for row in rows {
            let line = StoreJson { ascii: false }.write(row);
            let line = line.map_err(|source| StoreError::Unwritten {
                folder: R::FILE.name(),
                source,
            })?;
            self.add(&format!("{task_id}/{}", row.file()), &format!("{line}\n"))?;
        }
        if !rows.is_empty() {
            self.kinds.push(format!("{task_id}: {kind}"));
        }
        Ok(())
    }

    /// Appends `lines` to `folder`'s log, damaged ones too.
    #[cfg(feature = "test-helpers")]
    pub fn add_lines(
        &mut self,
        folder: &str,
        lines: &[String],
        kind: &str,
    ) -> Result<(), StoreError> {
        self.append_lines(folder, lines, kind)
    }

    /// Appends `lines` to `folder`'s log outside every task, each line ended; `kind` names the part in the commit.
    /// No line, no part.
    fn append_lines(
        &mut self,
        folder: &str,
        lines: &[String],
        kind: &str,
    ) -> Result<(), StoreError> {
        if lines.is_empty() {
            return Ok(());
        }
        let text: String = lines.iter().map(|line| format!("{line}\n")).collect();
        self.add(&format!("{folder}/{CURRENT}"), &text)?;
        self.kinds.push(format!("{folder}: {kind}"));
        Ok(())
    }

    /// Writes a hand-written file of a task whole, as `change` makes it from its text as this write left it; both
    /// texts. The task's log must exist. A link at the file or at its folder is refused, so the write lands in the
    /// task's own folder, and so is a file that is no UTF-8. An equal text writes nothing, and so does a change that
    /// refuses the text it was given.
    pub fn replace<E: From<StoreError>>(
        &mut self,
        task_id: &str,
        name: TaskFile,
        change: impl FnOnce(&str) -> Result<String, E>,
        kind: &str,
    ) -> Result<(String, String), E> {
        self.task_exists(task_id)?;
        let path = format!("{task_id}/{name}");
        let file = self.store.root.join(&path);
        let folder = file.parent().unwrap_or(&self.store.root);
        if folder.is_symlink() || file.is_symlink() || file.exists() && !file.is_file() {
            return Err(StoreError::NotOwnFile { path: file }.into());
        }
        // The file as on disk before the change runs, which landing checks, and as this write left it.
        let (old, held) = match self.replaced.iter().find(|(p, ..)| *p == path) {
            Some((_, old, new)) => (old.clone(), new.clone()),
            None => {
                self.look(&path, true)?;
                let old = self.store.disk(&path)?;
                let held = [
                    old.as_deref().unwrap_or_default(),
                    self.added(&path).unwrap_or_default(),
                ]
                .concat();
                (old, held)
            }
        };
        let before = String::from_utf8(held).map_err(|e| StoreError::NotUtf8 {
            path: file.clone(),
            source: e.utf8_error(),
        })?;
        let after = change(&before)?;
        if after != before {
            // The text this write appended is part of `after` now.
            self.added.retain(|(p, _)| *p != path);
            self.replaced.retain(|(p, ..)| *p != path);
            self.replaced.push((path, old, after.clone().into_bytes()));
            self.kinds.push(format!("{task_id}: {kind}"));
        }
        Ok((before, after))
    }

    /// Adds `text` to the end of `path`, after what this write added to it before, or to the text that replaces it.
    pub(crate) fn add(&mut self, path: &str, text: &str) -> Result<(), StoreError> {
        if let Some((.., new)) = self.replaced.iter_mut().find(|(p, ..)| p == path) {
            new.extend_from_slice(text.as_bytes());
            return Ok(());
        }
        self.before(path)?;
        match self.added.iter_mut().find(|(p, _)| p == path) {
            Some((_, added)) => added.extend_from_slice(text.as_bytes()),
            None => self.added.push((path.to_owned(), text.as_bytes().to_vec())),
        }
        Ok(())
    }

    /// Refuses `task_id` unless it is spelt as a task's id and its log exists, on disk or in this write.
    fn task_exists(&self, task_id: &str) -> Result<(), StoreError> {
        // A log that stands never goes, so nothing hangs on what it holds.
        let log = format!("{}/{CURRENT}", self.store.spelt(task_id)?);
        if self.before(&log)?.is_none() && self.added(&log).is_none() {
            return Err(StoreError::NoTask {
                task: task_id.to_owned(),
                root: self.store.root.clone(),
            });
        }
        Ok(())
    }

    /// Each file this write appends to, in the order it first added to it.
    pub(crate) fn added_paths(&self) -> impl Iterator<Item = &str> {
        self.added.iter().map(|(path, _)| path.as_str())
    }

    /// Each file whose text is another for this write than on the disk: it appends to it or writes it whole.
    pub(crate) fn changed_paths(&self) -> impl Iterator<Item = &str> {
        self.added_paths()
            .chain(self.replaced.iter().map(|(path, ..)| path.as_str()))
    }

    /// What this write added to `path`.
    pub(crate) fn added(&self, path: &str) -> Option<&[u8]> {
        self.added
            .iter()
            .find(|(p, _)| p == path)
            .map(|(_, data)| data.as_slice())
    }

    /// A file as the write first read it, for one only co writes; else as it is on disk now.
    fn before(&self, path: &str) -> Result<Option<Vec<u8>>, StoreError> {
        self.look(path, false)?;
        if !Store::owned(path) {
            return self.store.disk(path);
        }
        if let Some((_, data)) = self.base.borrow().iter().find(|(p, _)| p == path) {
            return Ok(data.clone());
        }
        let data = self.store.disk(path)?;
        self.base.borrow_mut().push((path.to_owned(), data.clone()));
        Ok(data)
    }

    /// The store's folders the write changes a file in, a task's by its id.
    pub(crate) fn folders(&self) -> BTreeSet<String> {
        let added = self.added.iter().map(|(path, _)| path);
        let replaced = self.replaced.iter().map(|(path, ..)| path);
        added
            .chain(replaced)
            .filter_map(|path| Store::folder_of(path))
            .chain(self.status.keys().map(String::as_str))
            .map(str::to_owned)
            .collect()
    }

    /// The message log's current file as this write has it, which the rotation after the write reads.
    pub(crate) fn message_log(&self) -> Result<Option<Vec<u8>>, StoreError> {
        self.read(&format!("{MESSAGES}/{CURRENT}"))
    }

    /// Checks that no hand file replaced whole changed since the write read it, then appends the files only co writes,
    /// writes each `status.md`, then the hand files, then the hand files replaced whole, and commits them. A cut before
    /// the commit leaves nothing of the first, which the next write restores; what was written to a hand file stays
    /// there. On an error all of it is taken back, unless git committed it before it failed. `tip` is the commit it goes on
    /// from.
    pub(crate) fn land(self, tip: &str) -> Result<Landed, StoreError> {
        let store = self.store;
        for (path, old, _) in &self.replaced {
            if store.disk(path)? != *old {
                return Err(StoreError::EditedWhileDeciding {
                    path: store.root.join(path),
                });
            }
        }
        let mut before: Vec<(String, Option<Vec<u8>>)> = Vec::new();
        let mut after: Vec<(String, Vec<u8>)> = Vec::new();
        let mut owned: Vec<(String, Vec<u8>)> = Vec::new();
        let landed = (|| {
            for (path, data) in &self.added {
                if Store::owned(path) {
                    let base = self.before(path)?;
                    if let Some(part) =
                        store.closes(path, base.as_deref().unwrap_or_default())?
                    {
                        // The part comes first: a reader, or a writer cut here, still finds each line.
                        let held = base.clone().unwrap_or_default();
                        before.push((part.clone(), store.disk(&part)?));
                        after.push((part.clone(), held.clone()));
                        store.replace(&part, &held)?;
                        before.push((path.clone(), base));
                        after.push((path.clone(), data.clone()));
                        store.replace(path, data)?;
                        continue;
                    }
                    after.push((
                        path.clone(),
                        [base.clone().unwrap_or_default().as_slice(), data].concat(),
                    ));
                    before.push((path.clone(), base));
                    store.append_bytes(path, data)?;
                }
            }
            for (task_id, text) in &self.status {
                let path = format!("{task_id}/{}", TaskFile::Status);
                let old = store.disk(&path)?;
                if old.as_ref() != Some(text) {
                    before.push((path.clone(), old));
                    after.push((path.clone(), text.clone()));
                    store.replace(&path, text)?;
                }
            }
            owned.clone_from(&after);
            let hand: Vec<String> = self
                .added
                .iter()
                .map(|(path, _)| path.clone())
                .filter(|path| !owned.iter().any(|(p, _)| p == path))
                .collect();
            for path in &hand {
                let old = store.disk(path)?;
                let data = self.added(path).unwrap_or_default();
                after.push((
                    path.clone(),
                    [old.clone().unwrap_or_default().as_slice(), data].concat(),
                ));
                before.push((path.clone(), old));
                store.append_bytes(path, data)?;
            }
            for (path, old, new) in &self.replaced {
                if store.disk(path)? != *old {
                    return Err(StoreError::EditedWhileDeciding {
                        path: store.root.join(path),
                    });
                }
                before.push((path.clone(), old.clone()));
                after.push((path.clone(), new.clone()));
                store.replace(path, new)?;
            }
            let changes = after.iter().map(|(path, data)| {
                let old = before
                    .iter()
                    .find(|(p, _)| p == path)
                    .and_then(|(_, old)| old.clone());
                (path.clone(), old, Some(data.clone()))
            });
            store.commit(tip, changes.collect(), &self.kinds.join("; "))
        })();
        let paths = || after.iter().map(|(path, _)| path.clone()).collect();
        let error = match landed {
            Ok(tip) => {
                return Ok(Landed {
                    tip: Some(tip),
                    paths: paths(),
                });
            }
            Err(error) => error,
        };
        // git may fail, or be given up on, after it moved the branch. Where that can't be told, the files stay as
        // written, since taking them back could leave HEAD ahead of the disk, and the caller hears that the write may
        // stand.
        match store.committed(if owned.is_empty() { &after } else { &owned }) {
            Ok(true) => {
                tracing::warn!(%error, "git failed after it committed the write, which stands");
                return Ok(Landed {
                    tip: store.tip().ok(),
                    paths: paths(),
                });
            }
            Ok(false) => {}
            Err(unread) => {
                return Err(StoreError::MayStand {
                    failed: Box::new(error),
                    unread: Box::new(unread),
                });
            }
        }
        if let Err(undo) = self.undo(&before, &after) {
            tracing::warn!(%undo, "taking back a failed write left part of it on disk; the next write restores it");
        }
        // Whoever read the store meanwhile has the lines that are gone again.
        store.journal_folders(&self.folders());
        Err(error)
    }

    /// Puts each file back as it was before the write, but a hand file somebody added to since, which is theirs.
    fn undo(
        &self,
        before: &[(String, Option<Vec<u8>>)],
        after: &[(String, Vec<u8>)],
    ) -> Result<(), StoreError> {
        let store = self.store;
        for (path, old) in before.iter().rev() {
            let Some(now) = store.disk(path)? else {
                continue;
            };
            // The file at which the write failed may take no change now either, and would keep the others from theirs.
            if old.as_ref() == Some(&now) {
                continue;
            }
            let wrote = after
                .iter()
                .find(|(p, _)| p == path)
                .map_or(&[][..], |(_, data)| data.as_slice());
            if !Store::owned(path) && !wrote.starts_with(&now) {
                continue;
            }
            let file = store.writable(path)?;
            let undone = match old {
                None => OnDisk(&file).remove(&store.root),
                Some(old) if now.starts_with(old) => fs::OpenOptions::new()
                    .write(true)
                    .open(&file)
                    .and_then(|f| f.set_len(old.len() as u64)),
                Some(old) => OnDisk(&file).replace(old),
            };
            undone.map_err(|source| StoreError::Io { path: file, source })?;
        }
        Ok(())
    }
}
