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
    sync::Arc,
};

use co_core::StoreJson;
use indexmap::IndexMap;
use jiff::Timestamp;

use super::{
    CURRENT,
    Store,
    StoreError,
};
use crate::{
    index::Index,
    log::{
        LogRow,
        TaskRow,
    },
    task::TaskFile,
};

/// One write in progress, under the store lock. Each method that adds to the store takes it, so nothing writes
/// outside a write, and reads through it see what it added.
pub struct Write<'s> {
    pub(crate) store: &'s Store,
    /// Each file only co writes, as the write first read it; none when it was missing.
    base: RefCell<Vec<(String, Option<Vec<u8>>)>>,
    /// The task index at this write's first look: nobody else writes while the lock holds.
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

/// What a write changes in a file: its content before and after, none when missing.
pub(crate) type Change = (String, Option<Vec<u8>>, Option<Vec<u8>>);

impl<'s> Write<'s> {
    pub(crate) fn new(store: &'s Store) -> Write<'s> {
        Write {
            store,
            base: RefCell::default(),
            index: OnceCell::new(),
            added: Vec::new(),
            replaced: Vec::new(),
            status: IndexMap::new(),
            kinds: Vec::new(),
        }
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

    /// Records the text of a hand-written file of a task as this write left it, as if [`Write::replace`] had written
    /// it: a commit names it with `kind` though no line of it changes.
    pub fn records(
        &mut self,
        task_id: &str,
        name: TaskFile,
        kind: &str,
    ) -> Result<(), StoreError> {
        self.task_exists(task_id)?;
        let path = format!("{task_id}/{name}");
        if !self.replaced.iter().any(|(p, ..)| *p == path) {
            let held = self.store.disk(&path)?;
            let text = held.clone().unwrap_or_default();
            self.replaced.push((path, held, text));
        }
        self.kinds.push(format!("{task_id}: {kind}"));
        Ok(())
    }

    /// Adds `text` to the end of `path`, after what this write added to it before, or to the text that replaces it.
    pub(crate) fn add(&mut self, path: &str, text: &str) -> Result<(), StoreError> {
        if let Some((.., new)) = self.replaced.iter_mut().find(|(p, ..)| p == path) {
            new.extend_from_slice(text.as_bytes());
            return Ok(());
        }
        self.store.aside(|| self.before(path))?;
        match self.added.iter_mut().find(|(p, _)| p == path) {
            Some((_, added)) => added.extend_from_slice(text.as_bytes()),
            None => self.added.push((path.to_owned(), text.as_bytes().to_vec())),
        }
        Ok(())
    }

    /// Refuses `task_id` unless it is spelt as a task's id and its log exists, on disk or in this write.
    fn task_exists(&self, task_id: &str) -> Result<(), StoreError> {
        let log = format!("{}/{CURRENT}", self.store.spelt(task_id)?);
        if self.store.aside(|| self.read(&log))?.is_none() {
            return Err(StoreError::NoTask {
                task: task_id.to_owned(),
                root: self.store.root.clone(),
            });
        }
        Ok(())
    }

    /// Writes `path` whole as `text`, over what the disk holds.
    pub(crate) fn write_whole(
        &mut self,
        path: &str,
        text: &str,
    ) -> Result<(), StoreError> {
        let old = self.store.disk(path)?;
        self.replaced
            .push((path.to_owned(), old, text.as_bytes().to_vec()));
        Ok(())
    }

    /// Each file this write writes whole, with its new content.
    pub(crate) fn replaced(&self) -> impl Iterator<Item = (&str, &[u8])> {
        self.replaced
            .iter()
            .map(|(path, _, new)| (path.as_str(), new.as_slice()))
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
        if !Store::owned(path) {
            return self.store.disk(path);
        }
        // What was read before without counting may be decided from now.
        self.store.see(path)?;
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

    /// Checks that no hand file replaced whole changed since the write read it, then appends the files only co writes,
    /// writes each `status.md`, then the hand files, then the hand files replaced whole; [`Laid::commit`] commits them. A
    /// cut before the commit leaves nothing of the first, which the next write restores; what was written to a hand file
    /// stays there. On an error all of it is taken back.
    pub(crate) fn lay(self) -> Result<Laid, StoreError> {
        let mut laid = Laid {
            kinds: self.kinds.clone(),
            folders: self.folders(),
            ..Laid::default()
        };
        match self.put(&mut laid) {
            Ok(()) => Ok(laid),
            Err(error) => {
                laid.take_back(self.store);
                Err(error)
            }
        }
    }

    /// Puts on the disk what this write changes, and notes in `laid` each file before it is touched.
    fn put(&self, laid: &mut Laid) -> Result<(), StoreError> {
        let store = self.store;
        for (path, old, _) in &self.replaced {
            self.stands(path, old.as_ref())?;
        }
        for (path, data) in &self.added {
            if Store::owned(path) {
                let base = self.before(path)?;
                let held = base.clone().unwrap_or_default();
                if let Some(part) = store.closes(path, &held)? {
                    // The part comes first: a reader, or a writer cut here, still finds each line.
                    laid.note(&part, store.disk(&part)?, held.clone());
                    store.replace(&part, &held)?;
                    laid.note(path, base, data.clone());
                    store.replace(path, data)?;
                    continue;
                }
                laid.note(path, base, [held.as_slice(), data].concat());
                store.append_bytes(path, data)?;
            }
        }
        for (task_id, text) in &self.status {
            let path = format!("{task_id}/{}", TaskFile::Status);
            let old = store.disk(&path)?;
            if old.as_ref() != Some(text) {
                laid.note(&path, old, text.clone());
                store.replace(&path, text)?;
            }
        }
        laid.owned = laid.changes.len();
        for (path, data) in self.added.iter().filter(|(path, _)| !Store::owned(path)) {
            let old = store.disk(path)?;
            let new = [old.as_deref().unwrap_or_default(), data].concat();
            laid.note(path, old, new);
            store.append_bytes(path, data)?;
        }
        for (path, old, new) in &self.replaced {
            self.stands(path, old.as_ref())?;
            laid.note(path, old.clone(), new.clone());
            store.replace(path, new)?;
        }
        Ok(())
    }

    /// Refused where the disk holds `path` otherwise than `old`, as this write read it.
    fn stands(&self, path: &str, old: Option<&Vec<u8>>) -> Result<(), StoreError> {
        match self.store.disk(path)?.as_ref() == old {
            true => Ok(()),
            false => Err(StoreError::EditedWhileDeciding {
                path: self.store.root.join(path),
            }),
        }
    }
}

/// What a write put on the disk, no commit's yet.
#[derive(Debug, Default)]
pub(crate) struct Laid {
    /// Each file with its content before and after, in the order they were written.
    changes: Vec<(String, Option<Vec<u8>>, Vec<u8>)>,
    /// How many of them, the first ones, are files only co writes.
    owned: usize,
    /// What each part of the write did, for the commit's subject.
    kinds: Vec<String>,
    /// The store's folders in which it changed a file.
    pub(crate) folders: BTreeSet<String>,
}

impl Laid {
    fn note(&mut self, path: &str, old: Option<Vec<u8>>, new: Vec<u8>) {
        self.changes.push((path.to_owned(), old, new));
    }

    /// Each file that it changed.
    pub(crate) fn paths(&self) -> impl Iterator<Item = String> {
        self.changes.iter().map(|(path, ..)| path.clone())
    }

    /// Commits `laid`, the writes on the disk in the order they were laid, by one commit onto `tip`; its id. A file that
    /// several of them changed goes from before the first to after the last.
    pub(crate) fn commit(
        store: &Store,
        laid: &[Laid],
        tip: &str,
    ) -> Result<String, StoreError> {
        let mut changes: IndexMap<&str, Change> = IndexMap::new();
        for (path, old, new) in laid.iter().flat_map(|one| &one.changes) {
            changes
                .entry(path)
                .or_insert_with(|| (path.clone(), old.clone(), None))
                .2 = Some(new.clone());
        }
        let kinds: Vec<&str> = laid
            .iter()
            .flat_map(|one| one.kinds.iter().map(String::as_str))
            .collect();
        store.commit(tip, changes.into_values().collect(), &kinds.join("; "))
    }

    /// Whether the last commit holds what `laid` left in the files only co writes, or in all where they wrote none of
    /// those; an error where git can't say.
    pub(crate) fn stand(store: &Store, laid: &[Laid]) -> Result<bool, StoreError> {
        let owned = laid.iter().any(|one| one.owned > 0);
        let mut left: BTreeMap<&str, &[u8]> = BTreeMap::new();
        for one in laid {
            let held = if owned { one.owned } else { one.changes.len() };
            left.extend(
                one.changes[..held]
                    .iter()
                    .map(|(path, _, new)| (path.as_str(), new.as_slice())),
            );
        }
        store.committed(&left)
    }

    /// Takes this write off the disk, after each one laid later.
    pub(crate) fn take_back(&self, store: &Store) {
        if let Err(undo) = self.undo(store) {
            tracing::warn!(%undo, "taking back a failed write left part of it on disk; the next write restores it");
        }
        // Whoever read the store meanwhile has the lines that are gone again.
        store.journal_folders(&self.folders);
    }

    /// Puts each file back as it was before the write, but a hand file somebody added to since, which is theirs.
    fn undo(&self, store: &Store) -> Result<(), StoreError> {
        for (path, old, wrote) in self.changes.iter().rev() {
            let Some(now) = store.disk(path)? else {
                continue;
            };
            // The file at which the write failed may take no change now either, and would keep the others from theirs.
            if old.as_ref() == Some(&now) {
                continue;
            }
            if !Store::owned(path) && !wrote.starts_with(&now) {
                continue;
            }
            let file = store.writable(path)?;
            let undone = match old {
                None => store.on_disk(path).remove(),
                Some(old) if now.starts_with(old) => {
                    store.on_disk(path).cut(old.len() as u64)
                }
                Some(old) => store.on_disk(path).replace(old),
            };
            undone.map_err(|source| StoreError::Io { path: file, source })?;
        }
        Ok(())
    }
}
