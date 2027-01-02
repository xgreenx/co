//! The store open to write.

use std::{
    cell::Cell,
    collections::{
        BTreeMap,
        hash_map::Entry,
    },
    fmt,
    fs::{
        self,
        File,
    },
    ops::Deref,
    os::unix::fs::MetadataExt,
    path::{
        Path,
        PathBuf,
    },
    sync::{
        Arc,
        Mutex,
    },
    thread,
    time::Instant,
};

use co_core::{
    Approvals,
    Clock,
    CommandRunner,
    Fold as _,
    GitDir,
    RunError,
    Sha,
    Whole as _,
    company::remote,
};
use co_sys::FileLock;

use super::{
    BRANCH,
    CURRENT,
    HEADS,
    HELD,
    LiveStore,
    MESSAGES,
    ROTATE_AT,
    ReadStore,
    Remake,
    SEEN,
    StoreError,
    Unpublished,
    Way,
    Write,
    Writers,
    files::Blob,
    hold::{
        Hold,
        Left,
    },
    logs::Number,
    turn::Turn,
};
use crate::{
    publish::{
        Held,
        Spawn,
        UNPUBLISHED,
    },
    task::TaskFile,
};

/// How co changes a file only it writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kept {
    /// Lines go on at its end, and none goes.
    Appended,
    /// It is written anew from what the logs hold.
    Rewritten,
}

/// The files only co writes, and how; everything else in the store is also edited by hand.
const OWNED: [(&str, Kept); 11] = [
    ("*/events.jsonl", Kept::Appended),
    ("*/events-*.jsonl", Kept::Appended),
    ("*/answers.jsonl", Kept::Appended),
    ("*/answers/*", Kept::Appended),
    ("*/kept-answers/*", Kept::Appended),
    ("*/steps.jsonl", Kept::Appended),
    ("messages/*.jsonl", Kept::Appended),
    ("*/status.md", Kept::Rewritten),
    ("*/.status-*", Kept::Rewritten),
    ("*/threads/*", Kept::Appended),
    ("*/meetings.md", Kept::Rewritten),
];

/// The lock of the store's start, in the main checkout's git folder.
pub(crate) const START: &str = "co-store-start.lock";

/// The store open to write; every write goes through [`Store::write`], and every read through the [`ReadStore`] it is.
pub struct Store {
    read: Arc<ReadStore>,
    writers: Writers,
    /// What starts a publisher once a write leaves commits origin's branch lacks; none publishes nothing.
    publish: Option<Box<Spawn>>,
    /// The company's store, when this store is a copy beside it: each write that would land there is refused.
    beside: Option<LiveStore>,
    /// Who applies its writes; none, and it applies them itself.
    way: Option<Box<dyn Way>>,
    /// How its last write left the store, where it keeps that: then it looks at the store again only once another wrote.
    pub(crate) left: Option<Mutex<Option<Left>>>,
    /// What origin's branch lacked at this commit of it, when git was last asked. A write adds none older.
    lacked: Mutex<Option<(Sha, Unpublished)>>,
}

impl Deref for Store {
    type Target = ReadStore;

    fn deref(&self) -> &ReadStore {
        &self.read
    }
}

impl AsRef<ReadStore> for Store {
    fn as_ref(&self) -> &ReadStore {
        &self.read
    }
}

impl fmt::Debug for Store {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Store")
            .field("read", &self.read)
            .field("writers", &self.writers)
            .field("beside", &self.beside)
            .finish_non_exhaustive()
    }
}

/// This thread's write of a store, from its start to its end; ends it, and lets its lock go, when dropped.
pub(crate) struct Writing<'s> {
    store: &'s Store,
    /// When it took the store lock, and the lock's number; none before that and once it let the lock go.
    held: Cell<Option<(Instant, Turn)>>,
}

impl<'s> Writing<'s> {
    /// The write this thread starts; none inside another of the same store, which holds the lock it would wait for.
    pub(crate) fn enter(store: &'s Store) -> Result<Writing<'s>, StoreError> {
        match store.writing().entry(thread::current().id()) {
            Entry::Occupied(_) => Err(StoreError::Nested),
            Entry::Vacant(entry) => {
                entry.insert(None);
                Ok(Writing {
                    store,
                    held: Cell::new(None),
                })
            }
        }
    }

    /// Holds the store lock until [`Writing::release`]: each git the write runs in the store holds it too.
    pub(crate) fn hold(&self, lock: File, turn: Turn) {
        self.store
            .writing()
            .insert(thread::current().id(), Some(lock));
        self.held.set(Some((Instant::now(), turn)));
    }

    /// Lets the store lock go, the store whole; the lock's number then. A write that ends without this leaves the next one
    /// to settle the store.
    pub(crate) fn release(&self) -> Option<Turn> {
        let lock = self
            .store
            .writing()
            .insert(thread::current().id(), None)
            .flatten();
        let ended = self
            .held
            .get()
            .zip(lock)
            .map(|((_, turn), lock)| turn.end(&lock));
        self.tell_held();
        ended?
            .inspect_err(
                |error| tracing::debug!(%error, "co-store: the next write settles the store"),
            )
            .ok()
    }

    /// Tells, at debug level under [`HELD`], how long the write held the store lock: every other writer of the store
    /// waited that long.
    fn tell_held(&self) {
        if let Some((since, _)) = self.held.take() {
            let held = since.elapsed();
            tracing::debug!(
                target: HELD,
                store = %self.store.root.display(),
                held_us = u64::try_from(held.as_micros()).unwrap_or(u64::MAX),
                "co-store: a write held the store lock"
            );
        }
    }
}

impl Drop for Writing<'_> {
    fn drop(&mut self) {
        self.store.writing().remove(&thread::current().id());
        self.tell_held();
    }
}

impl Store {
    /// A plain folder of tasks: no git, every write lands on disk alone.
    pub fn folder(root: impl Into<PathBuf>) -> Store {
        Store::over(ReadStore::folder(root), Writers::Any)
    }

    /// The `tasks` branch's work tree at `root`, written from `writers`, its git run by `process`.
    pub fn branch(
        root: impl Into<PathBuf>,
        writers: Writers,
        process: impl CommandRunner + Send + Sync + 'static,
    ) -> Store {
        Store::over(ReadStore::branch(root, process), writers)
    }

    /// A new store's two halves joined.
    fn over(read: ReadStore, writers: Writers) -> Store {
        Store {
            read: Arc::new(read),
            writers,
            publish: None,
            beside: None,
            way: None,
            left: None,
            lacked: Mutex::default(),
        }
    }

    /// This store to read, for who writes nothing.
    pub fn reading(&self) -> &Arc<ReadStore> {
        &self.read
    }

    /// The company's store, `.tasks/` in the main checkout `main`, written from the checkout the approvals name, else from
    /// `main` itself.
    pub fn company(
        main: &Path,
        approvals: &Approvals,
        process: impl CommandRunner + Send + Sync + 'static,
    ) -> Store {
        let writer = approvals.writer.clone().unwrap_or_else(|| main.to_owned());
        Store::branch(
            Store::company_folder(main),
            Writers::Only(Some(writer)),
            process,
        )
    }

    /// The company store's folder in the main checkout `main`.
    pub fn company_folder(main: &Path) -> PathBuf {
        main.join(".tasks")
    }

    /// The `file` in the folder of the company's task `task`, in the main checkout `main`.
    pub fn company_file(main: &Path, task: &str, file: TaskFile) -> PathBuf {
        Store::company_folder(main).join(task).join(file.name())
    }

    /// This store with its events' times told by `clock`.
    pub fn with_clock(self, clock: impl Clock + Send + Sync + 'static) -> Store {
        Store {
            read: Arc::new(ReadStore {
                clock: Arc::new(clock),
                ..self.unread()
            }),
            ..self
        }
    }

    /// What this store reads by, with nothing read yet.
    fn unread(&self) -> ReadStore {
        ReadStore {
            git: self.read.git,
            process: Arc::clone(&self.read.process),
            clock: Arc::clone(&self.read.clock),
            applied: self.read.applied,
            ..ReadStore::folder(&self.read.root)
        }
    }

    /// This store as a copy beside the company's store `live`: each write whose file would land in `live`, through a
    /// link in this store's folder, is refused before it touches the disk.
    pub fn beside(self, live: LiveStore) -> Store {
        Store {
            beside: Some(live),
            ..self
        }
    }

    /// This store, starting `publish` after each write that leaves commits origin's branch lacks.
    pub fn publishing(self, publish: Spawn) -> Store {
        Store {
            publish: Some(Box::new(publish)),
            ..self
        }
    }

    /// This store, its writes handed over by `way`: none is applied here.
    pub fn handing(self, way: impl Way + 'static) -> Store {
        Store {
            way: Some(Box::new(way)),
            ..self
        }
    }

    /// This store, for the one who applies the others' writes: a write looks for edits by hand where another program wrote
    /// since this store's last write, where that one failed, and where the last look is a minute old. A log edited meanwhile
    /// is found by the first write that adds to it. A read of every task looks at the logs by the same rule.
    pub fn applying(self) -> Store {
        Store {
            read: Arc::new(ReadStore {
                applied: true,
                ..self.unread()
            }),
            left: Some(Mutex::default()),
            ..self
        }
    }

    /// Whether its writes start a publisher, which leaves each task's `status.md`.
    pub(crate) fn publishes(&self) -> bool {
        self.publish.is_some()
    }

    /// Whether only co writes `path`, in any spelling a disk that ignores case finds it by.
    pub fn owned(path: &str) -> bool {
        Store::kept(path).is_some()
    }

    /// How co changes `path` where only co writes it.
    pub(crate) fn kept(path: &str) -> Option<Kept> {
        let folded = path.fold();
        let parts = segments(&folded);
        OWNED.iter().find_map(|(pattern, kept)| {
            let pattern: Vec<&str> = pattern.split('/').collect();
            let fits = pattern.len() == parts.len()
                && pattern.iter().zip(&parts).all(|(p, part)| matches(p, part));
            fits.then_some(*kept)
        })
    }

    /// Holds the store lock over one write: what `decide` adds through its [`Write`], and whatever it decides from,
    /// lands in one commit, or nothing does, and the folders it changed go to the journal. An error from
    /// `decide` writes nothing. Whether anything is to settle first is asked before the lock, and the commit is then
    /// the one git that starts under it. Where another write was at work meanwhile, git is asked under it for the files
    /// that write changed, and nothing more.
    ///
    /// Where the store hands its writes over, `decide` runs without the lock, and once more each time a file it read
    /// moved meanwhile: it changes nothing but its [`Write`]. So it does in a store that is [`Store::applying`] and finds
    /// a log edited by hand.
    pub fn write<T, E: From<StoreError>>(
        &self,
        mut decide: impl FnMut(&mut Write<'_>) -> Result<T, E>,
    ) -> Result<T, E> {
        match &self.way {
            Some(way) => self.hand_over(&**way, &mut decide),
            None => self.write_here(decide),
        }
    }

    /// [`Store::write`] by this program itself, whoever else takes writes.
    pub(crate) fn write_here<T, E: From<StoreError>>(
        &self,
        mut decide: impl FnMut(&mut Write<'_>) -> Result<T, E>,
    ) -> Result<T, E> {
        loop {
            let hold = Hold::take(self)?;
            let known = hold.known;
            let (decided, laid) = match hold.lay(&mut decide) {
                Ok(made) => made,
                Err(refused) => {
                    hold.release();
                    return Err(refused);
                }
            };
            match hold.land(vec![laid]) {
                Ok(()) => return Ok(decided),
                // Nothing looked for that edit: the next round settles it.
                Err(StoreError::EditedOutside { .. }) if known => {}
                Err(error) => return Err(error.into()),
            }
        }
    }

    /// `write` of the lines `lines` makes from `folder`'s log as it stands under the store lock; a refusal from
    /// `lines` writes nothing.
    #[cfg(feature = "test-helpers")]
    pub fn log<E: From<StoreError>>(
        &self,
        folder: &str,
        kind: &str,
        mut lines: impl FnMut(&str) -> Result<Vec<String>, E>,
    ) -> Result<(), E> {
        self.write(|write| {
            let lines = lines(&write.read_log(folder)?)?;
            Ok(write.add_lines(folder, &lines, kind)?)
        })
    }

    /// Whether the last commit holds each of these files as given; an error where git can't say.
    pub(crate) fn committed(
        &self,
        files: &BTreeMap<&str, &[u8]>,
    ) -> Result<bool, StoreError> {
        if !self.git || files.is_empty() {
            return Ok(false);
        }
        let mut args = vec!["ls-tree", "-z", "HEAD", "--"];
        args.extend(files.keys());
        let listed = self.run(&args, None)?;
        let held: BTreeMap<&str, Blob> = listed
            .split('\0')
            .filter_map(|entry| entry.split_once('\t'))
            .filter_map(|(meta, path)| {
                Some((path, Blob::from(meta.split_whitespace().nth(2)?)))
            })
            .collect();
        Ok(files
            .iter()
            .all(|(path, data)| held.get(path) == Some(&Blob::of(Some(data)))))
    }

    /// Renames the message log to an older one once it passed [`ROTATE_AT`], in a commit of its own. The write that
    /// filled it is committed, so a rename that fails takes nothing from it, and the next write tries again.
    /// Answers the files that a commit then renamed; `tip` is the commit of the write.
    pub(crate) fn rotate(&self, tip: &str, data: &[u8]) -> Vec<String> {
        if data.len() <= ROTATE_AT {
            return Vec::new();
        }
        let current = format!("{MESSAGES}/{CURRENT}");
        let Ok(names) = self.logs(MESSAGES) else {
            return Vec::new();
        };
        let last = names
            .iter()
            .filter_map(|name| Number::of(name).value())
            .max()
            .unwrap_or(0);
        let Some(number) = last.checked_add(1) else {
            tracing::warn!(log = %current, "co-store: the log is not renamed: its older files' numbers reach the end of u64");
            return Vec::new();
        };
        let older = format!("{MESSAGES}/{number:04}.jsonl");
        let (log, file) = match (self.writable(&current), self.writable(&older)) {
            (Ok(log), Ok(file)) => (log, file),
            (Err(error), _) | (_, Err(error)) => {
                tracing::warn!(log = %current, %error, "co-store: a later write renames the log");
                return Vec::new();
            }
        };
        let names = vec![current.clone(), older.clone()];
        let renamed = fs::rename(&log, &file)
            .map_err(|e| self.io(&current, e))
            .and_then(|()| {
                let changes = vec![
                    (current.clone(), Some(data.to_vec()), None),
                    (older.clone(), None, Some(data.to_vec())),
                ];
                self.commit(tip, changes, &format!("{MESSAGES}: {number:04}.jsonl"))
            });
        let Err(error) = renamed else {
            return names;
        };
        if matches!(
            self.committed(&BTreeMap::from([(older.as_str(), data)])),
            Ok(true)
        ) {
            return names;
        }
        if matches!((file.try_exists(), log.try_exists()), (Ok(true), Ok(false)))
            && let Err(e) = fs::rename(&file, &log)
        {
            tracing::warn!(log = %log.display(), renamed = %file.display(), error = %e, "co-store: the log did not get its name back");
        }
        tracing::warn!(log = %current, %error, "co-store: a later write renames the log");
        Vec::new()
    }

    /// Starts the publisher when origin's branch lacks commits, or where that can't be told, and none is at work: one at
    /// work looks for this write once it let the lock go. Says what waits once the oldest of it waited a minute; until then
    /// git is asked once for each commit of origin's branch.
    pub(crate) fn publish_after(&self) {
        let seen = GitDir::of(&self.root).and_then(|git| git.commit(SEEN));
        if !seen.as_ref().is_some_and(|seen| self.waits_briefly(seen)) {
            match self.unpublished() {
                Ok(None) => return,
                Ok(Some(waiting)) => {
                    if waiting.age(self.now()) > UNPUBLISHED {
                        tracing::warn!(commits = waiting.count, since = %waiting.since, "co-store: commits wait for co publish");
                    }
                    *self.lacked.lock().whole() = seen.map(|seen| (seen, waiting));
                }
                Err(error) => {
                    tracing::warn!(%error, "co-store: what waits for co publish is unknown")
                }
            }
        }
        let Some(publish) = &self.publish else {
            return;
        };
        // The look lets the lock go before the start, or the publisher would find it held and leave.
        let at_work = Held::of(self).map(|held| held.is_none());
        let at_work = at_work.unwrap_or_else(|error| {
            tracing::warn!(%error, "co-store: whether a publisher is at work is unknown");
            false
        });
        if !at_work {
            publish.start();
        }
    }

    /// Whether git told at the commit `seen` of origin's branch what it lacks, and the oldest of it waited no minute.
    fn waits_briefly(&self, seen: &Sha) -> bool {
        let lacked = self.lacked.lock().whole();
        let waiting = lacked.as_ref().filter(|(at, _)| at == seen);
        waiting.is_some_and(|(_, waiting)| waiting.age(self.now()) <= UNPUBLISHED)
    }

    /// Whether this store may write: the company's is written from one checkout, since two clones that both wrote would
    /// give out the same ids.
    pub(crate) fn may_write(&self) -> Result<(), StoreError> {
        let allowed = match &self.writers {
            Writers::Any => return Ok(()),
            Writers::Only(allowed) => allowed.as_ref().ok_or(StoreError::NoWriter)?,
        };
        let here = self.checkout();
        let same = match (fs::metadata(allowed), fs::metadata(&here)) {
            (Ok(a), Ok(b)) => a.dev() == b.dev() && a.ino() == b.ino(),
            _ => false,
        };
        if !same {
            return Err(StoreError::OtherWriter {
                allowed: allowed.clone(),
                here,
            });
        }
        Ok(())
    }

    /// Makes the store writable: a plain folder, the branch, or a new branch when origin has none or the company
    /// has no remote. The work tree is made
    /// under the checkout's start lock, so two writers of a new clone make it once. Nothing is made where this store may
    /// not write.
    pub fn start(&self) -> Result<(), StoreError> {
        if self.git && self.present()? {
            return Ok(());
        }
        self.may_write()?;
        if !self.git {
            return fs::create_dir_all(&self.root).map_err(|e| self.io("", e));
        }
        let starting = self.start_lock()?;
        let started = self.start_held();
        drop(starting);
        started
    }

    /// [`Store::start`] under the start lock.
    fn start_held(&self) -> Result<(), StoreError> {
        if self.make_tree(Remake::Yes)? {
            return Ok(());
        }
        let main = self.checkout();
        let at_origin = remote()
            && !self
                .git_in(&main)
                .run(&["ls-remote", "origin", HEADS], None)?
                .trim()
                .is_empty();
        if at_origin {
            self.git_in(&main)
                .run(&["fetch", "-q", "origin", &format!("{HEADS}:{SEEN}")], None)?;
            self.make_tree(Remake::Yes)?;
            return Ok(());
        }
        let first = self.first_commit(&main)?;
        self.exclude()?;
        let root = self.root.display().to_string();
        self.git_in(&main).run(
            &["worktree", "add", "-q", "-b", BRANCH, &root, &first],
            None,
        )?;
        Ok(())
    }

    /// The commit a new store starts from, on no branch yet: when git refuses it, as it does without a user name, no
    /// branch and no work tree stand.
    fn first_commit(&self, main: &Path) -> Result<String, StoreError> {
        let git = self.git_in(main);
        let object = |args: &[&str], input: String| -> Result<String, RunError> {
            let made = git.bytes(args, input.into_bytes())?;
            Ok(String::from_utf8_lossy(&made).trim().to_owned())
        };
        let ignored = object(&["hash-object", "-w", "--stdin"], ".lock\n".to_owned())?;
        let tree = object(&["mktree"], format!("100644 blob {ignored}\t.gitignore\n"))?;
        Ok(object(
            &["commit-tree", &tree, "-m", "Start the task store"],
            String::new(),
        )?)
    }

    /// The lock a writer holds while it makes the store's work tree: a `flock` in the main checkout's git folder, since
    /// the store lock lives in the work tree it makes.
    fn start_lock(&self) -> Result<FileLock, StoreError> {
        let path = self.common_dir()?.join(START);
        FileLock::open(&path).map_err(|source| StoreError::Io { path, source })
    }

    /// The lock of the index, for whoever writes it; one that also holds the store lock took that first. Without it git's
    /// own lock would fail the second of two.
    pub(crate) fn index_lock(&self) -> Result<FileLock, StoreError> {
        let path = self.index_lock_file()?;
        FileLock::open(&path).map_err(|source| StoreError::Io { path, source })
    }

    /// The file of the index's lock.
    fn index_lock_file(&self) -> Result<PathBuf, StoreError> {
        Ok(self.git_folder()?.join("co-index.lock"))
    }

    /// Brings the index to the branch for `paths`, the files of a write that landed, once the store lock is free: the
    /// next look then finds nothing to settle. It takes them from the disk, so an edit made since shows as one. Where another holds the index, or this fails, the next write settles it.
    pub(crate) fn follow_index(&self, paths: &[String]) {
        if !self.git || paths.is_empty() {
            return;
        }
        let followed = (|| {
            let path = self.index_lock_file()?;
            let Some(lock) = FileLock::try_open(&path)
                .map_err(|source| StoreError::Io { path, source })?
            else {
                return Ok(());
            };
            // A `git reset` of these paths looks at every file of the index again, and costs as much as a status.
            let paths = paths.join("\0").into_bytes();
            let args = ["update-index", "--add", "--remove", "-z", "--stdin"];
            self.git_in(&self.root).bytes(&args, paths)?;
            drop(lock);
            Ok::<_, StoreError>(())
        })();
        if let Err(error) = followed {
            tracing::debug!(%error, "co-store: the next write brings the index to the branch");
        }
    }

    /// Appends to a file of the store.
    pub(crate) fn append_bytes(&self, path: &str, data: &[u8]) -> Result<(), StoreError> {
        self.writable(path)?;
        self.on_disk(path)
            .append(data)
            .map_err(|e| self.io(path, e))
    }

    /// Writes a file of the store whole.
    pub(crate) fn replace(&self, path: &str, data: &[u8]) -> Result<(), StoreError> {
        self.writable(path)?;
        self.on_disk(path)
            .replace(data)
            .map_err(|e| self.io(path, e))
    }

    /// The file of the store at `path`, to write: refused on a copy when it lands in the company's store beside it.
    pub(crate) fn writable(&self, path: &str) -> Result<PathBuf, StoreError> {
        let file = self.root.join(path);
        match self.beside.is_some_and(|live| live.holds(&file)) {
            true => Err(StoreError::IntoLive { path: file }),
            false => Ok(file),
        }
    }
}

/// A path's parts, without an empty one or a `.`.
fn segments(path: &str) -> Vec<&str> {
    path.split('/')
        .filter(|part| !part.is_empty() && *part != ".")
        .collect()
}

/// Whether `part` matches one part of a pattern, where `*` stands for any run of characters.
fn matches(pattern: &str, part: &str) -> bool {
    match pattern.split_once('*') {
        None => pattern == part,
        Some((head, tail)) => {
            part.len() >= head.len() + tail.len()
                && part.starts_with(head)
                && part.ends_with(tail)
        }
    }
}
