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
    sync::Arc,
    thread,
    time::Instant,
};

use co_core::{
    Approvals,
    Clock,
    CommandRunner,
    Fold as _,
    RunError,
};
use co_sys::FileLock;

use super::{
    BRANCH,
    By,
    CURRENT,
    HEADS,
    HELD,
    Handed,
    Hands,
    LiveStore,
    MESSAGES,
    ROTATE_AT,
    ReadStore,
    Remake,
    SEEN,
    StoreError,
    Unhanded,
    Unlanded,
    Write,
    Writers,
    Wrote,
    files::{
        Blob,
        OnDisk,
    },
    logs::Number,
    turn::{
        LOCK,
        Turn,
    },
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
const OWNED: [(&str, Kept); 10] = [
    ("*/events.jsonl", Kept::Appended),
    ("*/events-*.jsonl", Kept::Appended),
    ("*/answers.jsonl", Kept::Appended),
    ("*/answers/*", Kept::Appended),
    ("*/steps.jsonl", Kept::Appended),
    ("messages/*.jsonl", Kept::Appended),
    ("*/status.md", Kept::Rewritten),
    ("*/.status-*", Kept::Rewritten),
    ("*/threads/*", Kept::Appended),
    ("*/meetings.md", Kept::Rewritten),
];

/// The store open to write; every write goes through [`Store::write`], and every read through the [`ReadStore`] it is.
pub struct Store {
    read: Arc<ReadStore>,
    writers: Writers,
    /// What starts a publisher once a write leaves commits origin's branch lacks; none publishes nothing.
    publish: Option<Box<Spawn>>,
    /// The company's store, when this store is a copy beside it: each write that would land there is refused.
    beside: Option<LiveStore>,
    /// What takes each write first; none lands them all from here.
    hands: Option<Arc<dyn Hands>>,
}

/// What became of a write that was offered to the daemon.
enum Offered<T> {
    /// It landed, or there was nothing to write.
    Done(T),
    /// What it was decided from moved.
    Again,
    /// Nobody took it.
    Untaken,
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
struct Writing<'s> {
    store: &'s Store,
    /// When it took the store lock, and the lock's number; none before that and once it let the lock go.
    held: Cell<Option<(Instant, Turn)>>,
}

impl<'s> Writing<'s> {
    /// The write this thread starts; none inside another of the same store, which holds the lock it would wait for.
    fn enter(store: &'s Store) -> Result<Writing<'s>, StoreError> {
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
    fn hold(&self, lock: File, turn: Turn) {
        self.store
            .writing()
            .insert(thread::current().id(), Some(lock));
        self.held.set(Some((Instant::now(), turn)));
    }

    /// Lets the store lock go, the store whole. A write that ends without this leaves the next one to settle the store.
    fn release(&self) {
        let lock = self
            .store
            .writing()
            .insert(thread::current().id(), None)
            .flatten();
        if let (Some((_, turn)), Some(lock)) = (self.held.get(), lock)
            && let Err(error) = turn.end(&lock)
        {
            tracing::debug!(%error, "co-store: the next write settles the store");
        }
        self.tell_held();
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
            hands: None,
        }
    }

    /// This store to read, for who writes nothing.
    pub fn reading(&self) -> &Arc<ReadStore> {
        &self.read
    }

    /// The company's store, `.tasks/` in the main checkout `main`, written from the checkout the approvals name.
    pub fn company(
        main: &Path,
        approvals: &Approvals,
        process: impl CommandRunner + Send + Sync + 'static,
    ) -> Store {
        Store::branch(
            Store::company_folder(main),
            Writers::Only(approvals.writer.clone()),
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
                git: self.read.git,
                process: Arc::clone(&self.read.process),
                clock: Arc::new(clock),
                ..ReadStore::folder(&self.read.root)
            }),
            ..self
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

    /// This store, offering each write to `hands` before it lands one itself.
    pub fn handing(self, hands: Arc<dyn Hands>) -> Store {
        Store {
            hands: Some(hands),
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

    /// How often a write is decided for the daemon before it lands from here.
    const OFFERS: usize = 3;

    /// One write: what `decide` adds through its [`Write`] lands in one commit, or nothing does. It is offered to what
    /// takes this store's writes, for which `decide` runs outside the store lock, and again each time that something it
    /// read moved meanwhile; so it changes nothing but its `Write`. Where nobody takes it, it lands from here.
    pub fn write<T, E: From<StoreError>>(
        &self,
        mut decide: impl FnMut(&mut Write<'_>) -> Result<T, E>,
    ) -> Result<T, E> {
        if let Some(hands) = &self.hands {
            for _ in 0..Store::OFFERS {
                match self.offer(hands.as_ref(), &mut decide)? {
                    Offered::Done(decided) => return Ok(decided),
                    Offered::Again => {}
                    Offered::Untaken => break,
                }
            }
        }
        self.land(decide)
    }

    /// Decides one write outside the store lock and hands it to `hands`.
    fn offer<T, E: From<StoreError>>(
        &self,
        hands: &dyn Hands,
        decide: &mut impl FnMut(&mut Write<'_>) -> Result<T, E>,
    ) -> Result<Offered<T>, E> {
        let writing = Writing::enter(self)?;
        self.may_write()?;
        self.start()?;
        let mut write = Write::outside(self);
        let decided = match decide(&mut write) {
            Ok(decided) => decided,
            // It may have refused what a write read by half; one that stands is refused for good.
            Err(refused) => {
                return match write.holds()? {
                    true => Err(refused),
                    false => Ok(Offered::Again),
                };
            }
        };
        let holds = write.holds()?;
        let Some(handed) = write.handed() else {
            return Ok(Offered::Untaken);
        };
        if handed.is_empty() && holds {
            return Ok(Offered::Done(decided));
        }
        if !holds {
            return Ok(Offered::Again);
        }
        if handed.size() > Handed::MOST {
            return Ok(Offered::Untaken);
        }
        let answer = hands.hand(&handed);
        drop(writing);
        match answer {
            Ok(Wrote::Landed) => Ok(Offered::Done(decided)),
            Ok(Wrote::Stale(path)) => {
                tracing::debug!(%path, "co-store: a write is decided again");
                Ok(Offered::Again)
            }
            Ok(Wrote::Untaken(what)) => {
                tracing::debug!(%what, "co-store: the daemon does not take this write");
                Ok(Offered::Untaken)
            }
            Err(Unhanded::NotTaken) => Ok(Offered::Untaken),
            Ok(Wrote::Refused(why)) => Err(StoreError::Refused { why }.into()),
            Ok(Wrote::MayStand(why)) | Err(Unhanded::MayStand(why)) => {
                Err(StoreError::HandedMayStand { why }.into())
            }
        }
    }

    /// Lands `handed` for `by`: what it did, where that is no failure of the store.
    pub fn take_in(&self, handed: &Handed, by: By<'_>) -> Result<Wrote, StoreError> {
        match self.land(|write| write.take_in(handed, by)) {
            Ok(()) => Ok(Wrote::Landed),
            Err(Unlanded::Answered(answer)) => Ok(answer),
            Err(Unlanded::Store(error @ StoreError::MayStand { .. })) => {
                Ok(Wrote::MayStand(error.to_string()))
            }
            Err(Unlanded::Store(error)) => Err(error),
        }
    }

    /// Holds the store lock over one write: what `decide` adds through its [`Write`], and whatever it decides from,
    /// lands in one commit, or nothing does, and the folders it changed go to the journal. An error from
    /// `decide` writes nothing. Whether anything is to settle first is asked before the lock, and again under it where
    /// another write came in between; the commit is then the one git that starts under it.
    fn land<T, E: From<StoreError>>(
        &self,
        decide: impl FnOnce(&mut Write<'_>) -> Result<T, E>,
    ) -> Result<T, E> {
        let writing = Writing::enter(self)?;
        self.may_write()?;
        self.start()?;
        let look = match self.git {
            true => {
                self.own_tree()?;
                self.guard();
                self.committer()?;
                Some(self.look()?)
            }
            false => None,
        };
        let path = self.root.join(LOCK);
        let (lock, before, turn) =
            Turn::take(&path).map_err(|source| StoreError::Io { path, source })?;
        writing.hold(lock, turn);
        let tip = match look {
            None => String::new(),
            // A write by a co that does not count its turns shows in the branch.
            Some(Some(look)) if Some(look.turn) == before && self.tip()? == look.tip => {
                look.tip
            }
            Some(_) => {
                self.settle()?;
                self.tip()?
            }
        };
        let mut write = Write::new(self);
        let decided = match decide(&mut write) {
            Ok(decided) => decided,
            Err(refused) => {
                writing.release();
                return Err(refused);
            }
        };
        let current = write.message_log()?;
        let folders = write.folders();
        let landed = match write.land(&tip) {
            Ok(landed) => landed,
            // The files stay as written, and HEAD may hold them: readers and the publisher hear of them as of any write.
            Err(error @ StoreError::MayStand { .. }) => {
                self.journal_folders(&folders);
                drop(writing);
                self.publish_after();
                return Err(error.into());
            }
            Err(error) => return Err(error.into()),
        };
        self.journal_folders(&folders);
        let renamed = match &landed.tip {
            Some(tip) => self.rotate(tip, current.as_deref().unwrap_or_default()),
            // The next write renames the log.
            None => Vec::new(),
        };
        writing.release();
        drop(writing);
        self.follow_index(&[landed.paths, renamed].concat());
        self.publish_after();
        Ok(decided)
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
        files: &[(String, Vec<u8>)],
    ) -> Result<bool, StoreError> {
        if !self.git || files.is_empty() {
            return Ok(false);
        }
        let mut args = vec!["ls-tree", "-z", "HEAD", "--"];
        args.extend(files.iter().map(|(path, _)| path.as_str()));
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
            .all(|(path, data)| held.get(path.as_str()) == Some(&Blob::of(Some(data)))))
    }

    /// Renames the message log to an older one once it passed [`ROTATE_AT`], in a commit of its own. The write that
    /// filled it is committed, so a rename that fails takes nothing from it, and the next write tries again.
    /// Answers the files that a commit then renamed; `tip` is the commit of the write.
    fn rotate(&self, tip: &str, data: &[u8]) -> Vec<String> {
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
        if matches!(self.committed(&[(older, data.to_vec())]), Ok(true)) {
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
    /// work looks for this write once it let the lock go. Says what waits once the oldest of it waited a minute.
    fn publish_after(&self) {
        match self.unpublished() {
            Ok(None) => return,
            Ok(Some(waiting)) if waiting.age(self.now()) > UNPUBLISHED => {
                tracing::warn!(commits = waiting.count, since = %waiting.since, "co-store: commits wait for co publish");
            }
            Ok(Some(_)) => {}
            Err(error) => {
                tracing::warn!(%error, "co-store: what waits for co publish is unknown")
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

    /// Whether this store may write: the company's is written from one checkout, since two clones that both wrote would
    /// give out the same ids.
    fn may_write(&self) -> Result<(), StoreError> {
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

    /// Makes the store writable: a plain folder, the branch, or a new branch when origin has none. The work tree is made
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
        if !self
            .git_in(&main)
            .run(&["ls-remote", "origin", HEADS], None)?
            .trim()
            .is_empty()
        {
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
        let path = self.common_dir()?.join("co-store-start.lock");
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
    fn follow_index(&self, paths: &[String]) {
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
        OnDisk(&self.writable(path)?)
            .append(data)
            .map_err(|e| self.io(path, e))
    }

    /// Writes a file of the store whole.
    pub(crate) fn replace(&self, path: &str, data: &[u8]) -> Result<(), StoreError> {
        OnDisk(&self.writable(path)?)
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
