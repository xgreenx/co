//! A write that a command decides without the store lock and hands to the daemon, which applies it under its own.
//!
//! While a thread decides, the store notes each file it reads and how that stood just before. The one who applies the
//! write looks at each again under the lock: where one moved, nothing is written and the command decides anew.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    io,
    sync::Arc,
    thread,
    time::{
        Duration,
        Instant,
    },
};

use co_core::{
    ChangeId,
    FileStamp,
    Whole as _,
};
use serde::{
    Deserialize,
    Serialize,
};

use super::{
    CURRENT,
    ReadStore,
    Store,
    StoreError,
    Write,
    hold::Hold,
    turn::{
        LOCK,
        Turn,
    },
    writing::{
        Kept,
        Writing,
    },
};
use crate::task::{
    Task,
    TaskFile,
};

/// How long a command decides anew, because a file moved or a write was beside its refusal. After that it gives up on the
/// write, and the refusal stands.
const ANEW: Duration = Duration::from_secs(20);

/// The longest a step's name in a commit's subject is.
const KIND: usize = 200;

/// A decided write as data: what it was decided from, and what it changes. A task's `status.md` is none of it: the
/// publisher of the one who applies it makes that from the log.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Handed {
    /// Each file it was decided from, and how that stood; none where there was none.
    read: BTreeMap<String, Option<FileStamp>>,
    /// The names in the store's folder, where it was decided from them.
    names: Option<BTreeSet<String>>,
    /// What goes to the end of each file.
    added: Vec<(String, String)>,
    /// The new text of each file written whole.
    replaced: Vec<(String, String)>,
    /// What each part of it did, for the commit's subject.
    kinds: Vec<String>,
}

/// What became of a write that was handed over.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Hand {
    /// It is kept.
    Kept,
    /// This file, or the store's folder, is another since it was read: nothing is written.
    Moved(String),
}

/// Why the one who applies a write takes none of it.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum NotOurs {
    /// A path that no write of a command changes.
    #[error("{0:?} is no file that a command writes")]
    Path(String),
    /// A step's name that is no single line, or a long one.
    #[error("{0:?} is no name of a step")]
    Kind(String),
    /// A text goes over a file that the write did not read.
    #[error("{0:?} is written whole and was not read")]
    Unread(String),
    /// Lines go to a text of a task that stands, which a command writes whole.
    #[error("{0:?} is a text of a task that stands, and only a new task's begins so")]
    Standing(String),
    /// Lines that do not end.
    #[error("what goes to {0:?} ends in half a line")]
    Unended(String),
}

/// The way to the one who applies a command's writes.
pub trait Way: Send + Sync {
    /// Hands `handed` over. An error where nobody takes it: then nothing is written.
    fn hand(&self, handed: &Handed) -> Result<Hand, StoreError>;
}

/// What a thread that decides a write read so far.
#[derive(Debug, Default)]
pub(crate) struct Seen {
    /// Each file, how it stood before its first read, and whether the write was decided from it.
    files: BTreeMap<String, (Option<FileStamp>, bool)>,
    names: Option<BTreeSet<String>>,
    /// Reads count as none of the decision's.
    aside: bool,
}

/// A thread's decision under way; dropped, the store notes its reads no more.
struct Deciding<'s>(&'s ReadStore);

impl<'s> Deciding<'s> {
    fn begin(store: &'s ReadStore) -> Deciding<'s> {
        let seen = Seen::default();
        store
            .seen
            .lock()
            .whole()
            .insert(thread::current().id(), seen);
        Deciding(store)
    }

    fn seen(&self) -> Seen {
        let mut all = self.0.seen.lock().whole();
        all.remove(&thread::current().id()).unwrap_or_default()
    }
}

impl Drop for Deciding<'_> {
    fn drop(&mut self) {
        self.seen();
    }
}

impl ReadStore {
    /// Notes that this thread reads the file at `path`, where it decides a write: called before the read, so a change
    /// between the two shows.
    pub(crate) fn see(&self, path: &str) -> Result<(), StoreError> {
        let mut all = self.seen.lock().whole();
        let Some(seen) = all.get_mut(&thread::current().id()) else {
            return Ok(());
        };
        let counts = !seen.aside;
        if let Some((_, counted)) = seen.files.get_mut(path) {
            *counted |= counts;
            return Ok(());
        }
        let stamp = self.standing_at(path)?;
        seen.files.insert(path.to_owned(), (stamp, counts));
        Ok(())
    }

    /// Notes that this thread goes by the names in the store's folder.
    pub(crate) fn see_names(&self, names: &[String]) {
        let mut all = self.seen.lock().whole();
        if let Some(seen) = all.get_mut(&thread::current().id())
            && !seen.aside
        {
            seen.names
                .get_or_insert_with(|| names.iter().cloned().collect());
        }
    }

    /// `read`, whose reads count as none of the decision's: what a write only appends to never holds it back.
    pub(crate) fn aside<T>(&self, read: impl FnOnce() -> T) -> T {
        let turn = |aside: bool| -> bool {
            let mut all = self.seen.lock().whole();
            all.get_mut(&thread::current().id())
                .is_some_and(|seen| std::mem::replace(&mut seen.aside, aside))
        };
        let before = turn(true);
        let answer = read();
        turn(before);
        answer
    }

    fn standing_at(&self, path: &str) -> Result<Option<FileStamp>, StoreError> {
        let file = self.root.join(path);
        match FileStamp::of(&file) {
            // A name that is no folder holds no file.
            Err(e) if e.kind() == io::ErrorKind::NotADirectory => Ok(None),
            stamp => stamp.map_err(|source| StoreError::Io { path: file, source }),
        }
    }
}

impl Handed {
    /// `write`, decided from what `seen` tells; none where it changes nothing.
    fn of(write: &Write<'_>, seen: Seen) -> Result<Option<Handed>, StoreError> {
        let text = |path: &str, data: &[u8]| {
            String::from_utf8(data.to_vec()).map_err(|e| StoreError::NotUtf8 {
                path: write.store.root.join(path),
                source: e.utf8_error(),
            })
        };
        let mut added = Vec::new();
        for path in write.added_paths() {
            let data = write.added(path).unwrap_or_default();
            added.push((path.to_owned(), text(path, data)?));
        }
        let mut replaced = Vec::new();
        for (path, new) in write.replaced() {
            replaced.push((path.to_owned(), text(path, new)?));
        }
        if added.is_empty() && replaced.is_empty() {
            return Ok(None);
        }
        let read = seen
            .files
            .into_iter()
            .filter_map(|(path, (stamp, counted))| {
                let whole = replaced.iter().any(|(whole, _)| *whole == path);
                (counted || whole).then_some((path, stamp))
            });
        Ok(Some(Handed {
            read: read.collect(),
            names: seen.names,
            added,
            replaced,
            kinds: write.kinds.clone(),
        }))
    }

    /// Each line it adds, with its file.
    pub fn lines(&self) -> impl Iterator<Item = (&str, &str)> {
        self.added
            .iter()
            .flat_map(|(path, text)| text.lines().map(move |line| (path.as_str(), line)))
    }

    /// Each file it writes whole, with its new text.
    pub fn whole(&self) -> impl Iterator<Item = (&str, &str)> {
        self.replaced
            .iter()
            .map(|(path, text)| (path.as_str(), text.as_str()))
    }

    /// Refused unless each path is a file that a command writes, and each step's name fits a commit's subject.
    fn sound(&self) -> Result<(), NotOurs> {
        for (path, text) in &self.added {
            let appended = Store::kept(path) == Some(Kept::Appended);
            let grows =
                appended && !Handed::is_closed(path) && !Handed::is_beside_threads(path);
            if !Handed::plain(path) || !(grows || Handed::by_hand(path)) {
                return Err(NotOurs::Path(path.clone()));
            }
            if !appended && !self.begins_task_of(path) {
                return Err(NotOurs::Standing(path.clone()));
            }
            if appended && !text.ends_with('\n') {
                return Err(NotOurs::Unended(path.clone()));
            }
        }
        for (path, _) in &self.replaced {
            if !Handed::plain(path) || !Handed::by_hand(path) {
                return Err(NotOurs::Path(path.clone()));
            }
            if !self.read.contains_key(path) {
                return Err(NotOurs::Unread(path.clone()));
            }
        }
        if let Some(path) = self.read.keys().find(|path| !Handed::plain(path)) {
            return Err(NotOurs::Path(path.clone()));
        }
        match self
            .kinds
            .iter()
            .find(|kind| kind.len() > KIND || kind.chars().any(char::is_control))
        {
            Some(kind) => Err(NotOurs::Kind(kind.clone())),
            None => Ok(()),
        }
    }

    /// Whether `path` is spelt in the letters the store's files have and stays in the store: it ends up in a stream of
    /// commands for git, where a line end would begin another. Capitals stand in a task's id and in the name of a change's
    /// thread alone, since a disk that ignores case opens `T-0001/Intake.md` as `T-0001/intake.md`.
    fn plain(path: &str) -> bool {
        let small =
            |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b"._-".contains(&b);
        let folder = match path.rsplit_once('/') {
            Some((folder, name)) if Handed::is_thread_of_change(folder, name) => folder,
            _ => path,
        };
        folder.split('/').all(|part| {
            let spelt = !part.is_empty() && !part.starts_with('.');
            Task::is_id(part) || spelt && part.bytes().all(small)
        })
    }

    /// Whether `name` in `folder` is the thread of a change by its number, as [`Task::thread_path`] names it.
    fn is_thread_of_change(folder: &str, name: &str) -> bool {
        folder.ends_with("/threads")
            && name
                .strip_suffix(".md")
                .is_some_and(|number| number.parse::<ChangeId>().is_ok())
    }

    /// Whether `path` is a log that no command adds to: an older part, which the store itself cuts off, or a task's
    /// `answers.jsonl` of an earlier version.
    fn is_closed(path: &str) -> bool {
        path.split_once('/').is_some_and(|(folder, name)| {
            let log = !name.contains('/') && name.ends_with(".jsonl");
            log && name != CURRENT
                && !(Task::is_id(folder) && name == TaskFile::Steps.name())
        })
    }

    /// Whether `path` lies among a task's threads and is none: each thread is Markdown.
    fn is_beside_threads(path: &str) -> bool {
        path.split_once('/').is_some_and(|(_, name)| {
            name.starts_with("threads/") && !name.ends_with(".md")
        })
    }

    /// Whether `path` is a text in a task's folder that people write too.
    fn by_hand(path: &str) -> bool {
        path.split_once('/').is_some_and(|(task, name)| {
            Task::is_id(task) && !name.contains('/') && name.ends_with(".md")
        }) && Store::kept(path).is_none()
    }

    /// Whether it writes the log of the task whose file `path` is.
    fn begins_task_of(&self, path: &str) -> bool {
        let task = path.split_once('/').map_or("", |(task, _)| task);
        let log = format!("{task}/{CURRENT}");
        self.added.iter().any(|(path, _)| *path == log)
    }

    /// The first text of a task it adds to where the task stands already: its creation alone writes texts so.
    fn adds_to_standing(&self, store: &ReadStore) -> Result<Option<String>, StoreError> {
        for (path, _) in self.added.iter().filter(|(path, _)| Handed::by_hand(path)) {
            let task = path.split_once('/').map_or("", |(task, _)| task);
            if store.standing_at(&format!("{task}/{CURRENT}"))?.is_some() {
                return Ok(Some(path.clone()));
            }
        }
        Ok(None)
    }

    /// Fills `write` with what it changes, where nothing it was decided from moved and `allowed` lets it pass.
    fn apply<E: From<StoreError> + From<NotOurs>>(
        &self,
        write: &mut Write<'_>,
        allowed: &mut impl FnMut(&Handed) -> Result<(), E>,
    ) -> Result<Hand, E> {
        let store = write.store;
        if let Some(path) = self.moved(store)? {
            return Ok(Hand::Moved(path));
        }
        if let Some(path) = self.adds_to_standing(store)? {
            return Err(NotOurs::Standing(path).into());
        }
        allowed(self)?;
        write.fill(self)?;
        Ok(Hand::Kept)
    }

    /// The first of what it was decided from that is another now.
    fn moved(&self, store: &ReadStore) -> Result<Option<String>, StoreError> {
        for (path, stamp) in &self.read {
            if store.standing_at(path)? != *stamp {
                return Ok(Some(path.clone()));
            }
        }
        if let Some(names) = &self.names
            && store.names()?.into_iter().collect::<BTreeSet<_>>() != *names
        {
            return Ok(Some("the list of tasks".to_owned()));
        }
        Ok(None)
    }
}

impl Store {
    /// Decides a write without the lock and hands it over, anew for as long as a file it was decided from moves; none
    /// where nobody takes writes there. What hands nothing over, a refusal above all, stands once no write was at work
    /// while it was decided: between two files of one write it reads the one new and the other old. After
    /// [`ANEW`] the last refusal stands all the same.
    pub(crate) fn hand_over<T, E: From<StoreError>>(
        &self,
        way: &dyn Way,
        decide: &mut impl FnMut(&mut Write<'_>) -> Result<T, E>,
    ) -> Result<T, E> {
        let _writing = Writing::enter(self)?;
        self.start()?;
        let since = Instant::now();
        let path = self.root.join(LOCK);
        let unread = |source| StoreError::Io {
            path: path.clone(),
            source,
        };
        let mut before = Turn::at(&path)
            .map_err(unread)?
            .filter(|turn| turn.is_whole());
        loop {
            let deciding = Deciding::begin(self);
            let mut write = Write::new(self);
            let decided = decide(&mut write);
            let handed = match &decided {
                Ok(_) => Handed::of(&write, deciding.seen())?,
                Err(_) => None,
            };
            let Some(handed) = handed else {
                if Turn::at(&path).map_err(unread)? == before || since.elapsed() >= ANEW {
                    return decided;
                }
                before = Turn::after_the_write(&path).map_err(unread)?;
                continue;
            };
            let decided = decided?;
            match way.hand(&handed)? {
                Hand::Kept => return Ok(decided),
                Hand::Moved(path) if since.elapsed() >= ANEW => {
                    return Err(StoreError::Moving { path }.into());
                }
                Hand::Moved(_) => {}
            }
        }
    }

    /// Applies `handed` under the store lock, where nothing it was decided from moved and `allowed` lets it pass.
    pub fn take<E: From<StoreError> + From<NotOurs>>(
        &self,
        handed: &Handed,
        mut allowed: impl FnMut(&Handed) -> Result<(), E>,
    ) -> Result<Hand, E> {
        handed.sound()?;
        self.write_here(|write| handed.apply(write, &mut allowed))
    }

    /// Applies each of `all`, as [`Store::take`] does, one after another in one commit; what became of each, in their
    /// order. `allowed` is asked of each by its place, with those before it applied to the files. The journal hears of all of them
    /// at the end, so whoever goes by it judges each as before the first: nobody has an answer from one of them yet. Where
    /// the commit fails, each is applied by itself, so none falls for another's fault.
    pub fn take_all<E: From<StoreError> + From<NotOurs>>(
        &self,
        all: &[Handed],
        mut allowed: impl FnMut(usize, &Handed) -> Result<(), E>,
    ) -> Vec<Result<Hand, E>> {
        let hold = match all.len() {
            0 | 1 => None,
            _ => Hold::take(self)
                .inspect_err(|error| tracing::debug!(%error, "co-store: each write is applied by itself"))
                .ok(),
        };
        let Some(hold) = hold else {
            let each = all.iter().enumerate();
            return each
                .map(|(at, one)| self.take(one, |handed| allowed(at, handed)))
                .collect();
        };
        let (mut made, mut laid) = (Vec::new(), Vec::new());
        for (at, handed) in all.iter().enumerate() {
            let applied = handed.sound().map_err(E::from).and_then(|()| {
                hold.lay(|write| handed.apply(write, &mut |handed| allowed(at, handed)))
            });
            made.push(applied.map(|(hand, one)| {
                laid.push(one);
                hand
            }));
        }
        let failed = match hold.land(laid) {
            Ok(()) => return made,
            Err(error) => error,
        };
        let kept = |made: &Result<Hand, E>| matches!(made, Ok(Hand::Kept));
        if let StoreError::MayStand { failed, unread } = failed {
            for one in made.iter_mut().filter(|one| kept(one)) {
                let (failed, unread) = (Arc::clone(&failed), Arc::clone(&unread));
                *one = Err(StoreError::MayStand { failed, unread }.into());
            }
            return made;
        }
        tracing::info!(error = %failed, writes = made.len(), "co-store: each write is applied by itself");
        for (at, one) in made.iter_mut().enumerate().filter(|(_, one)| kept(one)) {
            *one = self.take(&all[at], |handed| allowed(at, handed));
        }
        made
    }
}

impl Write<'_> {
    /// Takes in what `handed` changes.
    fn fill(&mut self, handed: &Handed) -> Result<(), StoreError> {
        for (path, text) in &handed.added {
            self.add(path, text)?;
        }
        for (path, text) in &handed.replaced {
            self.write_whole(path, text)?;
        }
        self.kinds.extend(handed.kinds.iter().cloned());
        Ok(())
    }
}
