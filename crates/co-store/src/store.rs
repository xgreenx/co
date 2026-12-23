//! The task store: task folders and logs under one root. The company's store is git-backed: `.tasks/` in the main
//! checkout is a work tree of the `tasks` branch, and each write is one commit there, with no network; `co publish`
//! publishes the commits.

mod files;
mod fold;
mod git;
mod journal;
mod live;
mod query;
mod snapshot;
mod tasks;
mod write;

use std::cell::Cell;
use std::collections::hash_map::Entry;
use std::collections::{BTreeMap, HashMap};
use std::ffi::OsStr;
use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write as _};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::str::Utf8Error;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::thread::{self, ThreadId};
use std::time::{Duration, Instant};

use co_core::{Approvals, Clock, CommandRunner, Done, Env, Fold as _, RunError, System, SystemClock};
use jiff::Timestamp;
use thiserror::Error;

use crate::publish::Spawn;
use crate::task::{Task, TaskFile};

pub use fold::Fold;
pub use journal::{JOURNAL, JOURNAL_LIMIT, JournalPlace, Journaled};
pub use live::LiveStore;
pub use snapshot::Snapshot;
pub use tasks::Writer;
pub use write::Write;

use files::Blob;
pub(crate) use files::OnDisk;
use fold::Number;
use git::Git;

/// The folder of the message log, outside every task.
pub const MESSAGES: &str = "messages";
/// A log's current file: a task's whole log, the message log's newest lines.
pub const CURRENT: &str = "events.jsonl";
/// The branch the store's work tree holds.
pub const BRANCH: &str = "tasks";
/// A write adds the whole current message log to git, so a log past this many bytes becomes an older one.
pub const ROTATE_AT: usize = 256 * 1024;
/// The target of the debug event that tells how long a write held the store lock, in `held_us`.
pub const HELD: &str = "co_store::lock";

/// Whether a store that was here and is gone is made again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Remake {
    /// A write brings it back.
    Yes,
    /// A read leaves it as it is.
    No,
}

/// What a checkout's git lists of its store.
#[derive(Debug, Clone, Copy, Default)]
struct Trees {
    /// A work tree at the store's path, there or gone.
    own: bool,
    /// Another work tree on the store's branch.
    elsewhere: bool,
}

/// The branch by its full name: git takes a tag named `tasks` or `origin/tasks` before the branch.
pub(crate) const HEADS: &str = "refs/heads/tasks";
/// Origin's branch as this clone last saw it.
pub(crate) const SEEN: &str = "refs/remotes/origin/tasks";
/// The commits [`SEEN`] does not have, all of them without it: a pattern, since without `[` git reads a folder.
pub(crate) const UNSEEN: [&str; 3] = [HEADS, "--not", "--remotes=origin/task[s]"];
/// The files only co writes; everything else in the store is also edited by hand.
const OWNED: [&str; 6] = [
    "*/events.jsonl",
    "messages/*.jsonl",
    "*/status.md",
    "*/.status-*",
    "*/threads/*",
    "*/meetings.md",
];
/// A write says what is unpublished once the oldest of it has waited this long.
const UNPUBLISHED: Duration = Duration::from_secs(60);
/// How often a write puts its files back when somebody edits them between its append and its commit.
const TRIES: usize = 3;
/// A merge or a cherry-pick somebody left unfinished: git's next commit would take its parents or its author.
const UNFINISHED: [&str; 2] = ["MERGE_HEAD", "CHERRY_PICK_HEAD"];
/// What `git status` says of a file the index holds as the last commit has it, or not at all: edited, untracked,
/// ignored. " D" may be one announced to the index and deleted since.
const UNSTAGED: [&str; 3] = [" M", "??", "!!"];
/// Why the store refused or failed a read or a write.
#[derive(Debug, Error)]
pub enum StoreError {
    /// A hand file changed between the read a write decided from and its write.
    #[error("{} was edited while this write decided from it; nothing was written: run the command again", path.display())]
    EditedWhileDeciding {
        /// The file.
        path: PathBuf,
    },
    /// A file only co writes was edited outside co after the write read it.
    #[error(
        "{} was edited outside co while this write decided from it; nothing was written: run the command again",
        path.display()
    )]
    EditedOutside {
        /// The file.
        path: PathBuf,
    },
    /// Files only co writes were edited outside co at each try to commit them.
    #[error("{} in {}: edited outside co at each of {TRIES} tries to write it", paths.join(", "), root.display())]
    EditedEachTry {
        /// The files.
        paths: Vec<String>,
        /// The store.
        root: PathBuf,
    },
    /// The work tree is not on the branch a write lands on.
    #[error(
        "{} is on {on}, and a write lands on {HEADS}: `git -C {} checkout {BRANCH}`, after the end of a rebase there",
        root.display(),
        root.display()
    )]
    OffBranch {
        /// The store.
        root: PathBuf,
        /// Where its work tree is: a branch, or no branch.
        on: String,
    },
    /// A repository stands where only co writes.
    #[error("{} is a repository where only co writes: move it out", path.display())]
    Repository {
        /// The folder.
        path: PathBuf,
    },
    /// The approvals name no checkout that writes the company's store.
    #[error("nothing may write the company's tasks: `[store] writer` in build/approvals.toml is missing")]
    NoWriter,
    /// Another checkout writes the company's store.
    #[error(
        "the company's tasks are written from {} alone (`[store] writer` in build/approvals.toml), not from {}",
        allowed.display(),
        here.display()
    )]
    OtherWriter {
        /// The checkout the approvals name.
        allowed: PathBuf,
        /// This store's checkout.
        here: PathBuf,
    },
    /// The store's work tree is gone from its checkout while git still has its branch or its entry, and a read of a file
    /// never makes it again.
    #[error(
        "the task store {root} is gone, and git still has it. Unless `git worktree list` shows its branch elsewhere, bring it back: \
         git -C {checkout} worktree add --force {root} {branch}",
        branch = BRANCH,
        root = root.display(),
        checkout = root.parent().unwrap_or(root).display()
    )]
    Gone {
        /// The store.
        root: PathBuf,
    },
    /// The store was opened to read.
    #[error("{} is open to read only, so nothing writes through it", root.display())]
    ReadOnly {
        /// The store.
        root: PathBuf,
    },
    /// A log's files were renamed or rewritten at each read of them.
    #[error("{}: its log files change faster than they can be read", log.display())]
    Churning {
        /// The log's folder.
        log: PathBuf,
    },
    /// A copy's write would land in the company's own store, through a link in the copy or a path that climbs out.
    #[error("{} lands in the company's own store: a copy of the store writes only into itself", path.display())]
    IntoLive {
        /// The file.
        path: PathBuf,
    },
    /// A link or something other than a file stands where a write replaces a task's file.
    #[error("{} is not a file of the task's own folder: a link, or something else stands there", path.display())]
    NotOwnFile {
        /// The file.
        path: PathBuf,
    },
    /// A task's file a write replaces is no UTF-8.
    #[error("{} is not UTF-8: {source}", path.display())]
    NotUtf8 {
        /// The file.
        path: PathBuf,
        /// Where it stops being UTF-8.
        source: Utf8Error,
    },
    /// No task folder of that id.
    #[error("no task {task} in {}", root.display())]
    NoTask {
        /// The id asked for.
        task: String,
        /// The store.
        root: PathBuf,
    },
    /// A task folder holds the highest number a task can have, so no new task has one.
    #[error("no task number is left past the highest in {}", root.display())]
    NoNumber {
        /// The store.
        root: PathBuf,
    },
    /// A write began inside another one on the same thread, which holds the lock it would wait for.
    #[error("a write began inside another one: the inner part takes the outer one's `Write`")]
    Nested,
    /// git failed or ran past its deadline.
    #[error(transparent)]
    Git(#[from] RunError),
    /// A git-backed store's checkout has its folder and no commit on the branch.
    #[error("{} has a task store and no commit on its branch, {HEADS}: {source}", checkout.display())]
    NoCommit {
        /// The main checkout.
        checkout: PathBuf,
        /// What git said.
        source: RunError,
    },
    /// git gave no blob for a file of a commit it listed.
    #[error("{place}/{path}: {said}")]
    NoBlob {
        /// The commit, as a snapshot names it.
        place: String,
        /// The file.
        path: String,
        /// What git said in its place.
        said: String,
    },
    /// A time the store read from git or a file's metadata is no time.
    #[error("{path}: its time reads as none: {source}")]
    Time {
        /// The file whose time it is.
        path: String,
        /// Why.
        source: jiff::Error,
    },
    /// A file of the store could not be read or written.
    #[error("{}: {source}", path.display())]
    Io {
        /// The file.
        path: PathBuf,
        /// Why.
        source: io::Error,
    },
}

/// Which checkout may write a store, if any: two clones that both wrote a git-backed one would give out the same ids.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Writers {
    /// Any checkout, as for a store of one test.
    Any,
    /// The checkout the approvals name; none when they name none, and then nothing writes.
    Only(Option<PathBuf>),
    /// No checkout: the store is open to read, as [`Store::read_only`] leaves it.
    Nobody,
}

/// The commits origin's branch does not have: how many, and when the oldest was made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Unpublished {
    /// How many.
    pub count: usize,
    /// When the oldest was committed.
    pub since: Timestamp,
}

impl Unpublished {
    /// How long the oldest has waited at `now`.
    pub fn age(&self, now: Timestamp) -> Duration {
        Duration::try_from(now - self.since).unwrap_or_default()
    }
}

impl fmt::Display for Unpublished {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} unpublished since {} UTC",
            self.count,
            self.since.strftime("%H:%M")
        )
    }
}

/// Task folders under one root; every write goes through [`Store::write`].
pub struct Store {
    root: PathBuf,
    git: bool,
    writers: Writers,
    process: Box<dyn CommandRunner + Send + Sync>,
    /// What tells the time an event records.
    clock: Box<dyn Clock + Send + Sync>,
    /// Each thread's write in progress, with the store lock once it holds it.
    writing: Mutex<HashMap<ThreadId, Option<File>>>,
    /// What starts a publisher once a write leaves commits origin's branch lacks; none publishes nothing.
    publish: Option<Box<Spawn>>,
    /// The company's store, when this store is a copy beside it: each write that would land there is refused.
    beside: Option<LiveStore>,
}

impl fmt::Debug for Store {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Store")
            .field("root", &self.root)
            .field("git", &self.git)
            .field("writers", &self.writers)
            .field("beside", &self.beside)
            .finish_non_exhaustive()
    }
}

/// This thread's write of a store, from its start to its end; ends it, and lets its lock go, when dropped.
struct Writing<'s> {
    store: &'s Store,
    /// When it took the store lock; none before that and once it let the lock go.
    held: Cell<Option<Instant>>,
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
    fn hold(&self, lock: File) {
        self.store.writing().insert(thread::current().id(), Some(lock));
        self.held.set(Some(Instant::now()));
    }

    /// Lets the store lock go.
    fn release(&self) {
        self.store.writing().insert(thread::current().id(), None);
        self.tell_held();
    }

    /// Tells, at debug level under [`HELD`], how long the write held the store lock: every other writer of the store
    /// waited that long.
    fn tell_held(&self) {
        if let Some(since) = self.held.take() {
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
        Store {
            root: root.into(),
            git: false,
            writers: Writers::Any,
            process: Box::new(System::default()),
            clock: Box::new(SystemClock),
            writing: Mutex::default(),
            publish: None,
            beside: None,
        }
    }

    /// The `tasks` branch's work tree at `root`, written from `writers`, its git run by `process`.
    pub fn branch(
        root: impl Into<PathBuf>,
        writers: Writers,
        process: impl CommandRunner + Send + Sync + 'static,
    ) -> Store {
        Store {
            root: root.into(),
            git: true,
            writers,
            process: Box::new(process),
            clock: Box::new(SystemClock),
            writing: Mutex::default(),
            publish: None,
            beside: None,
        }
    }

    /// The company's store, `.tasks/` in the main checkout `main`, written from the checkout the approvals name.
    pub fn company(main: &Path, approvals: &Approvals, process: impl CommandRunner + Send + Sync + 'static) -> Store {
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

    /// This store, open to read only: every write is refused before it takes the store lock, and no method makes it
    /// writable again.
    pub fn read_only(self) -> Store {
        Store {
            writers: Writers::Nobody,
            ..self
        }
    }

    /// This store with its events' times told by `clock`.
    pub fn with_clock(self, clock: impl Clock + Send + Sync + 'static) -> Store {
        Store {
            clock: Box::new(clock),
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

    /// Its folder.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Makes the store when its folder is missing: from origin's `tasks` branch, or as a new one.
    pub fn make(&self) -> Result<(), StoreError> {
        match self.root.exists() {
            true => Ok(()),
            false => self.start(),
        }
    }

    /// Whether the store holds nothing yet: no task, no message and no other log.
    pub fn is_new(&self) -> Result<bool, StoreError> {
        for entry in fs::read_dir(&self.root).map_err(|e| self.io("", e))? {
            let name = entry.map_err(|e| self.io("", e))?.file_name();
            if !name.as_encoded_bytes().starts_with(b".") {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Whether only co writes `path`, in any spelling a disk that ignores case finds it by.
    pub fn owned(path: &str) -> bool {
        let folded = path.fold();
        let parts = segments(&folded);
        OWNED.iter().any(|pattern| {
            let pattern: Vec<&str> = pattern.split('/').collect();
            pattern.len() == parts.len() && pattern.iter().zip(&parts).all(|(p, part)| matches(p, part))
        })
    }

    /// A regular file's content: git lists no named pipe, so nothing drops one, and a link's target is not ours. No
    /// file is read as absent from a store that is gone.
    pub fn disk(&self, path: &str) -> Result<Option<Vec<u8>>, StoreError> {
        let file = self.root.join(path);
        let content = OnDisk(&file)
            .read()
            .map_err(|source| StoreError::Io { path: file, source })?;
        if content.is_none() && self.git && !self.present()? && self.stood()? {
            return Err(self.gone());
        }
        Ok(content)
    }

    /// `folder`'s log outside every task, after the older files of the message log; empty when there is none yet.
    pub fn read_log(&self, folder: &str) -> Result<String, StoreError> {
        self.read_log_through(folder, |path| self.disk(path))
    }

    /// `folder`'s log as `commit` of the tasks branch holds it, after the message log's older files: the lines written
    /// by then, none appended since and none torn; empty when the commit holds none. Two gits read it, however many
    /// files it has.
    pub fn read_log_at(&self, folder: &str, commit: &str) -> Result<String, StoreError> {
        let listed = self.run(&["ls-tree", "-z", commit, "--", &format!("{folder}/")], None)?;
        let prefix = format!("{folder}/");
        let mut older = Vec::new();
        let mut current = None;
        for (meta, path) in listed.split('\0').filter_map(|entry| entry.split_once('\t')) {
            // A regular file of the folder itself, as the older files on disk are: no link, no folder.
            let mut kind = meta.split(' ');
            let regular = matches!((kind.next(), kind.next()), (Some("100644" | "100755"), Some("blob")));
            let Some(name) = path.strip_prefix(&prefix).filter(|name| regular && !name.contains('/')) else {
                continue;
            };
            if name == CURRENT {
                current = Some(name);
            } else if folder == MESSAGES && name.ends_with(".jsonl") {
                older.push(name);
            }
        }
        older.sort_by(|a, b| {
            Number::of(OsStr::new(a))
                .cmp(&Number::of(OsStr::new(b)))
                .then_with(|| a.cmp(b))
        });
        let objects: Vec<String> = older
            .into_iter()
            .chain(current)
            .map(|name| format!("{commit}:{prefix}{name}"))
            .collect();
        if objects.is_empty() {
            return Ok(String::new());
        }
        // git shows blobs one after another, each its bytes alone.
        let mut args = vec!["show"];
        args.extend(objects.iter().map(String::as_str));
        Ok(self.run(&args, None)?)
    }

    /// `folder`'s log, its current file as `read` has it. The current file is read first and left out when an older
    /// one begins with it, so a rename between the two reads neither hides a line nor doubles one; one taken back
    /// starts the read again, [`Store::uncrossed`] bounding how often.
    fn read_log_through(
        &self,
        folder: &str,
        read: impl Fn(&str) -> Result<Option<Vec<u8>>, StoreError>,
    ) -> Result<String, StoreError> {
        let path = format!("{folder}/{CURRENT}");
        self.uncrossed(folder, || {
            let found = read(&path)?;
            let current = String::from_utf8_lossy(found.as_deref().unwrap_or_default()).into_owned();
            if folder != MESSAGES {
                return Ok(Some(current));
            }
            let directory = self.root.join(folder);
            let Some(names) = self.older(folder)? else {
                return Ok(None);
            };
            let mut older = Vec::new();
            for name in names {
                let file = directory.join(&name);
                older.push(
                    OnDisk(&file)
                        .read()
                        .map_err(|source| StoreError::Io { path: file, source })?,
                );
            }
            if older.iter().any(Option::is_none) || found.is_none() && read(&path)?.is_some() {
                return Ok(None);
            }
            let older: Vec<String> = older
                .into_iter()
                .flatten()
                .map(|data| String::from_utf8_lossy(&data).into_owned())
                .collect();
            let held = older.iter().any(|text| text.starts_with(&current));
            Ok(Some(older.concat() + if held { "" } else { &current }))
        })
    }

    /// The size of the whole message log, which every command that needs a message reads.
    pub fn message_bytes(&self) -> u64 {
        let Ok(entries) = fs::read_dir(self.root.join(MESSAGES)) else {
            return 0;
        };
        entries
            .flatten()
            .filter(|entry| entry.file_name().as_encoded_bytes().ends_with(b".jsonl"))
            .filter_map(|entry| fs::metadata(entry.path()).ok())
            .filter(fs::Metadata::is_file)
            .map(|info| info.len())
            .sum()
    }

    /// Holds the store lock over one write: what `decide` adds through its [`Write`], and whatever it decides from,
    /// lands in one commit, or nothing does, and the tasks whose logs it landed go to the journal. An error from
    /// `decide` writes nothing.
    pub fn write<T, E: From<StoreError>>(&self, decide: impl FnOnce(&mut Write<'_>) -> Result<T, E>) -> Result<T, E> {
        let writing = Writing::enter(self)?;
        self.may_write()?;
        self.start()?;
        writing.hold(self.lock()?);
        if self.git {
            self.settle()?;
        }
        let mut write = Write::new(self);
        let decided = decide(&mut write)?;
        let current = write.message_log()?;
        let tasks = write.task_logs();
        write.land()?;
        if let Err(error) = self.journal_tasks(&tasks) {
            tracing::warn!(%error, "the journal misses a write's tasks: a reader that keeps them reads them at its next whole read");
        }
        self.rotate(current.as_deref().unwrap_or_default());
        writing.release();
        drop(writing);
        self.publish_after();
        Ok(decided)
    }

    /// `write` of the lines `lines` makes from `folder`'s log as it stands under the store lock; a refusal from
    /// `lines` writes nothing.
    pub fn log<E: From<StoreError>>(
        &self,
        folder: &str,
        kind: &str,
        lines: impl FnOnce(&str) -> Result<Vec<String>, E>,
    ) -> Result<(), E> {
        self.write(|write| {
            let lines = lines(&write.read_log(folder)?)?;
            Ok(write.add_lines(folder, &lines, kind)?)
        })
    }

    /// What origin's branch, as this clone last saw it, does not have yet; none when it has everything.
    pub fn unpublished(&self) -> Result<Option<Unpublished>, StoreError> {
        if !self.git || !self.present()? {
            return Ok(None);
        }
        let mut args = vec!["log", "--format=%cI"];
        args.extend(UNSEEN);
        let times = self.run(&args, None)?;
        let times: Vec<&str> = times.split_whitespace().collect();
        let Some(oldest) = times.last() else {
            return Ok(None);
        };
        let since = oldest.parse().map_err(|source| StoreError::Time {
            path: format!("{}: its oldest unpublished commit", self.root.display()),
            source,
        })?;
        Ok(Some(Unpublished {
            count: times.len(),
            since,
        }))
    }

    /// Commits one write: the files only co writes, each with its content before and after, and the hand files it
    /// added to. The commit holds exactly that: what was staged is compared with it, so an edit made meanwhile is put
    /// back, and a file that was not its last commit's when the write added to it stops the write.
    fn commit(&self, owned: &[write::Change], hand: &[String], message: &str) -> Result<(), StoreError> {
        if !self.git {
            return Ok(());
        }
        let paths: Vec<String> = owned
            .iter()
            .map(|(path, ..)| path.clone())
            .chain(hand.iter().cloned())
            .collect();
        let mut altered = Vec::new();
        for _ in 0..TRIES {
            self.run(&["add", "-f", "--sparse"], Some(&paths))?;
            let staged = self.staged()?;
            let others: Vec<String> = staged.keys().filter(|path| !paths.contains(path)).cloned().collect();
            if !others.is_empty() {
                self.run(&["reset", "-q"], Some(&others))?;
            }
            altered = owned
                .iter()
                .filter(|(path, before, after)| {
                    staged.get(path) != Some(&(Blob::of(before.as_deref()), Some(Blob::of(after.as_deref()))))
                })
                .collect();
            if altered.is_empty() {
                self.run(&["commit", "-q", "-m", message], None)?;
                return Ok(());
            }
            for (path, before, after) in &altered {
                if staged
                    .get(path)
                    .is_some_and(|(was, _)| *was != Blob::of(before.as_deref()))
                {
                    return Err(StoreError::EditedOutside {
                        path: self.root.join(path),
                    });
                }
                tracing::warn!(%path, "co-store: dropped a change no co write committed");
                match after {
                    None => match fs::remove_file(self.writable(path)?) {
                        Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(self.io(path, e)),
                        _ => {}
                    },
                    Some(after) => self.replace(path, after)?,
                }
            }
            // `add` takes a missing file for a mistake once the index has no entry of it.
            self.run(&["reset", "-q"], None)?;
            self.unflag()?;
        }
        Err(StoreError::EditedEachTry {
            paths: altered.iter().map(|(path, ..)| path.clone()).collect(),
            root: self.root.clone(),
        })
    }

    /// Whether the last commit holds each of these files as given.
    fn committed(&self, files: &[(String, Vec<u8>)]) -> bool {
        if !self.git || files.is_empty() {
            return false;
        }
        let mut args = vec!["ls-tree", "-z", "HEAD", "--"];
        args.extend(files.iter().map(|(path, _)| path.as_str()));
        let Ok(listed) = self.run(&args, None) else {
            return false;
        };
        let held: BTreeMap<&str, Blob> = listed
            .split('\0')
            .filter_map(|entry| entry.split_once('\t'))
            .filter_map(|(meta, path)| Some((path, Blob::from(meta.split_whitespace().nth(2)?))))
            .collect();
        files
            .iter()
            .all(|(path, data)| held.get(path.as_str()) == Some(&Blob::of(Some(data))))
    }

    /// Renames the message log to an older one once it passed [`ROTATE_AT`], in a commit of its own. The write that
    /// filled it is committed, so a rename that fails takes nothing from it, and the next write tries again.
    fn rotate(&self, data: &[u8]) {
        if data.len() <= ROTATE_AT {
            return;
        }
        let current = format!("{MESSAGES}/{CURRENT}");
        let Ok(names) = self.logs(MESSAGES) else {
            return;
        };
        let last = names
            .iter()
            .filter_map(|name| Number::of(name).value())
            .max()
            .unwrap_or(0);
        let Some(number) = last.checked_add(1) else {
            tracing::warn!(log = %current, "co-store: the log is not renamed: its older files' numbers reach the end of u64");
            return;
        };
        let older = format!("{MESSAGES}/{number:04}.jsonl");
        let (log, file) = match (self.writable(&current), self.writable(&older)) {
            (Ok(log), Ok(file)) => (log, file),
            (Err(error), _) | (_, Err(error)) => {
                tracing::warn!(log = %current, %error, "co-store: a later write renames the log");
                return;
            }
        };
        let renamed = fs::rename(&log, &file)
            .map_err(|e| self.io(&current, e))
            .and_then(|()| {
                let changes = [
                    (current.clone(), Some(data.to_vec()), None),
                    (older.clone(), None, Some(data.to_vec())),
                ];
                self.commit(&changes, &[], &format!("{MESSAGES}: {number:04}.jsonl"))
            });
        let Err(error) = renamed else {
            return;
        };
        if self.committed(&[(older, data.to_vec())]) {
            return;
        }
        if matches!((file.try_exists(), log.try_exists()), (Ok(true), Ok(false)))
            && let Err(e) = fs::rename(&file, &log)
        {
            tracing::warn!(log = %log.display(), renamed = %file.display(), error = %e, "co-store: the log did not get its name back");
        }
        self.unstage();
        tracing::warn!(log = %current, %error, "co-store: a later write renames the log");
    }

    /// Starts the publisher when origin's branch lacks commits, and says what waits once the oldest of it waited a
    /// minute.
    fn publish_after(&self) {
        let Ok(Some(waiting)) = self.unpublished() else {
            return;
        };
        if waiting.age(self.clock.now()) > UNPUBLISHED {
            tracing::warn!(commits = waiting.count, since = %waiting.since, "co-store: commits wait for co publish");
        }
        if let Some(publish) = &self.publish {
            publish.start();
        }
    }

    /// git in the store's work tree with `env` alone, however it ended, holding no store lock: the publisher's.
    pub(crate) fn git_as(&self, env: Env, args: &[&str]) -> Result<Done, RunError> {
        self.git_in(&self.root).with_env(env).ask(args)
    }

    /// The store's own git folder, where the publishers' lock is.
    pub(crate) fn own_git_folder(&self) -> Result<PathBuf, StoreError> {
        self.git_folder()
    }

    /// Whether this store may write: one open to read never does, and the company's is written from one checkout,
    /// since two clones that both wrote would give out the same ids.
    fn may_write(&self) -> Result<(), StoreError> {
        let allowed = match &self.writers {
            Writers::Any => return Ok(()),
            Writers::Nobody => {
                return Err(StoreError::ReadOnly {
                    root: self.root.clone(),
                });
            }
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

    /// The checkout whose `.tasks` this store is.
    fn checkout(&self) -> PathBuf {
        self.root.parent().map_or_else(|| PathBuf::from("/"), Path::to_path_buf)
    }

    /// Makes the store writable: a plain folder, the branch, or a new branch when origin has none. The work tree is made
    /// under the checkout's start lock, so two writers of a new clone make it once.
    fn start(&self) -> Result<(), StoreError> {
        if !self.git {
            return fs::create_dir_all(&self.root).map_err(|e| self.io("", e));
        }
        if self.present()? {
            return Ok(());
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
        self.exclude()?;
        let root = self.root.display().to_string();
        self.git_in(&main)
            .run(&["worktree", "add", "-q", "--orphan", "-b", BRANCH, &root], None)?;
        fs::write(self.root.join(".gitignore"), ".lock\n").map_err(|e| self.io(".gitignore", e))?;
        self.run(&["add", ".gitignore"], None)?;
        self.run(&["commit", "-q", "-m", "Start the task store"], None)?;
        Ok(())
    }

    /// Whether the store's work tree stands: only "not found" means that it does not, so a store this process may not
    /// read is an error.
    fn present(&self) -> Result<bool, StoreError> {
        self.root.join(".git").try_exists().map_err(|e| self.io(".git", e))
    }

    /// Checks the `tasks` branch out for a read of a new clone; a store that was here and is gone is an error. Whether
    /// a store exists after.
    fn check_out(&self) -> Result<bool, StoreError> {
        self.make_tree(Remake::No)
    }

    /// Checks out the `tasks` branch when this checkout has no store: the local branch, which may hold commits nobody
    /// published, else origin's as the clone last saw it. A store git still lists is made again as `remake` says.
    /// Whether a store exists after.
    fn make_tree(&self, remake: Remake) -> Result<bool, StoreError> {
        if self.present()? {
            return Ok(true);
        }
        let main = self.checkout();
        let local = self.has(HEADS)?;
        if !local && !self.has(SEEN)? {
            return Ok(false);
        }
        let trees = self.trees()?;
        if trees.own && remake == Remake::No {
            return Err(self.gone());
        }
        self.exclude()?;
        let root = self.root.display().to_string();
        let mut args = vec!["worktree", "add", "-q"];
        // `--force` checks a branch out twice as well, so only where no other work tree is on it.
        if trees.own && !trees.elsewhere {
            args.push("--force");
        }
        if local {
            args.extend([root.as_str(), BRANCH]);
        } else {
            args.extend(["-B", BRANCH, root.as_str(), SEEN]);
        }
        self.git_in(&main).run(&args, None)?;
        Ok(true)
    }

    /// Whether the checkout's git names the commit `reference`.
    fn has(&self, reference: &str) -> Result<bool, StoreError> {
        let done = self
            .git_in(&self.checkout())
            .ask(&["rev-parse", "--verify", "--quiet", reference])?;
        Ok(done.succeeded())
    }

    /// Whether there is a store whose work tree is absent: its branch, here or as origin's was last seen, outlives the
    /// entry git keeps of the work tree.
    fn stood(&self) -> Result<bool, StoreError> {
        Ok(self.has(HEADS)? || self.has(SEEN)? || self.trees()?.own)
    }

    /// The error of a read once this store's work tree is gone.
    fn gone(&self) -> StoreError {
        StoreError::Gone {
            root: self.root.clone(),
        }
    }

    /// What the checkout's git lists of this store.
    fn trees(&self) -> Result<Trees, StoreError> {
        let main = self.checkout();
        let own = fs::canonicalize(&main)
            .map_err(|source| StoreError::Io {
                path: main.clone(),
                source,
            })?
            .join(self.root.file_name().unwrap_or_default());
        let listed = self
            .git_in(&main)
            .run(&["worktree", "list", "--porcelain", "-z"], None)?;
        let on_branch = format!("branch {HEADS}");
        let mut trees = Trees::default();
        for tree in listed.split("\0\0") {
            let mut fields = tree.split('\0');
            let path = fields.next().and_then(|field| field.strip_prefix("worktree "));
            if path.is_some_and(|path| Path::new(path) == own) {
                trees.own = true;
            } else if fields.any(|field| field == on_branch) {
                trees.elsewhere = true;
            }
        }
        Ok(trees)
    }

    /// That git still holds this store's work tree: the error names the file that is gone from it.
    pub fn linked(&self) -> Result<(), StoreError> {
        if !self.git {
            return Ok(());
        }
        let head = self.git_folder()?.join("HEAD");
        fs::metadata(&head)
            .map(drop)
            .map_err(|source| StoreError::Io { path: head, source })
    }

    /// The folders that change when the store's work tree or its entry in git goes: the checkout, and git's list of
    /// the checkout's work trees.
    pub fn link_folders(&self) -> Result<Vec<PathBuf>, StoreError> {
        let entry = self.git_folder()?;
        Ok(entry
            .parent()
            .map(Path::to_path_buf)
            .into_iter()
            .chain([self.checkout()])
            .collect())
    }

    /// The main checkout's git folder, shared by its work trees.
    fn common_dir(&self) -> Result<PathBuf, StoreError> {
        let common = self
            .git_in(&self.checkout())
            .run(&["rev-parse", "--path-format=absolute", "--git-common-dir"], None)?;
        Ok(PathBuf::from(common.trim()))
    }

    /// The lock a writer holds while it makes the store's work tree: a `flock` in the main checkout's git folder, since
    /// the store lock lives in the work tree it makes.
    fn start_lock(&self) -> Result<File, StoreError> {
        let path = self.common_dir()?.join("co-store-start.lock");
        let lock = OpenOptions::new()
            .append(true)
            .create(true)
            .open(&path)
            .map_err(|source| StoreError::Io {
                path: path.clone(),
                source,
            })?;
        lock.lock().map_err(|source| StoreError::Io { path, source })?;
        Ok(lock)
    }

    /// Keeps the store's folder out of the main checkout's own changes, on a line of its own.
    fn exclude(&self) -> Result<(), StoreError> {
        let exclude = self.common_dir()?.join("info").join("exclude");
        let entry = format!("/{}/", self.root.file_name().unwrap_or_default().to_string_lossy());
        let io = |e| StoreError::Io {
            path: exclude.clone(),
            source: e,
        };
        let text = match fs::read(&exclude) {
            Ok(text) => text,
            Err(e) if e.kind() == io::ErrorKind::NotFound => Vec::new(),
            Err(e) => return Err(io(e)),
        };
        let listed = text
            .split(|byte| *byte == b'\n')
            .any(|line| line.strip_suffix(b"\r").unwrap_or(line) == entry.as_bytes());
        if listed {
            return Ok(());
        }
        let parted = if text.last().is_none_or(|byte| *byte == b'\n') {
            ""
        } else {
            "\n"
        };
        if let Some(info) = exclude.parent() {
            fs::create_dir_all(info).map_err(io)?;
        }
        OpenOptions::new()
            .append(true)
            .create(true)
            .open(&exclude)
            .and_then(|mut file| file.write_all(format!("{parted}{entry}\n").as_bytes()))
            .map_err(io)
    }

    /// The store lock: one writer at a time across the store, which also orders its git commits. It is a `flock`, so a
    /// git that inherited it keeps it after its writer is killed.
    fn lock(&self) -> Result<File, StoreError> {
        let path = self.root.join(".lock");
        let lock = OpenOptions::new()
            .append(true)
            .create(true)
            .open(&path)
            .map_err(|e| self.io(".lock", e))?;
        lock.lock().map_err(|source| StoreError::Io { path, source })?;
        Ok(lock)
    }

    /// Brings the store to its last commit: an uncommitted change to a file only co writes is dropped, and the edits
    /// people made to the others are committed.
    fn settle(&self) -> Result<(), StoreError> {
        let head = self.git_folder()?.join("HEAD");
        if fs::read_to_string(&head).ok().as_deref() != Some(&format!("ref: {HEADS}\n")) {
            // An older git's HEAD may be a link to the branch's file.
            let on = self.run(&["rev-parse", "--symbolic-full-name", "HEAD"], None)?;
            let on = on.trim();
            if on != HEADS {
                return Err(StoreError::OffBranch {
                    root: self.root.clone(),
                    on: if on == "HEAD" {
                        "no branch".to_owned()
                    } else {
                        on.to_owned()
                    },
                });
            }
        }
        let edits = self.drop_unwritten()?;
        if edits.is_empty() {
            return Ok(());
        }
        match self.run(&["add", "-A", "--ignore-errors"], Some(&edits)) {
            // An editor's own temporary file was gone again, or git cannot read one of them.
            Err(RunError::Failed { stderr, .. }) => {
                tracing::warn!(%stderr, "co-store: an edit waits for the next write");
            }
            Err(e) => return Err(e.into()),
            Ok(_) => {}
        }
        let staged = self.staged()?;
        let owned: Vec<String> = staged.keys().filter(|path| Store::owned(path)).cloned().collect();
        if !owned.is_empty() {
            self.run(&["reset", "-q"], Some(&owned))?;
        }
        if staged.len() > owned.len() {
            self.run(&["commit", "-q", "-m", "Edits to task files"], None)?;
        }
        Ok(())
    }

    /// Where git keeps this store's `HEAD`: a work tree's `.git` is a file that names it.
    fn git_folder(&self) -> Result<PathBuf, StoreError> {
        let link = self.root.join(".git");
        if link.is_dir() {
            return Ok(link);
        }
        let named = fs::read_to_string(&link).map_err(|e| self.io(".git", e))?;
        Ok(self
            .root
            .join(named.trim().strip_prefix("gitdir:").unwrap_or(named.trim()).trim()))
    }

    /// Each path the next commit changes, with its blob before and after; a link or a repository has no blob after.
    fn staged(&self) -> Result<BTreeMap<String, (Blob, Option<Blob>)>, StoreError> {
        let raw = self.run(
            &[
                "diff-index",
                "--cached",
                "--raw",
                "-z",
                "--no-renames",
                "--no-abbrev",
                "--ignore-submodules=none",
                "HEAD",
            ],
            None,
        )?;
        let fields: Vec<&str> = raw.split('\0').collect();
        let fields = &fields[..fields.len().saturating_sub(1)];
        Ok(fields
            .as_chunks::<2>()
            .0
            .iter()
            .filter_map(|[entry, path]| {
                let [_, mode, before, after, _] = entry.split_whitespace().collect::<Vec<_>>()[..] else {
                    return None;
                };
                let after = matches!(mode, "100644" | "000000").then(|| Blob::from(after));
                Some(((*path).to_owned(), (Blob::from(before), after)))
            })
            .collect())
    }

    /// Takes everything out of the next commit; best effort, since it follows a git that failed.
    fn unstage(&self) {
        if self.git
            && let Err(error) = self.run(&["reset", "-q"], None)
        {
            tracing::debug!(%error, "unstaging after a failed write");
        }
    }

    /// Restores the files only co writes (events, status, threads) to their last commit; returns the other paths that
    /// changed. co commits each write whole, so an uncommitted change to them is a write a crash cut short, or an edit
    /// that did not come through co; neither is published. An edit hidden from git by an ignore rule, an index flag, a
    /// link or another spelling of the name is one too.
    fn drop_unwritten(&self) -> Result<Vec<String>, StoreError> {
        self.unflag()?;
        let mut entries = self.status()?;
        let git = self.git_folder()?;
        if entries.iter().any(|(state, _)| !UNSTAGED.contains(&state.as_str()))
            || UNFINISHED
                .iter()
                .any(|name| git.join(name).try_exists().unwrap_or(true))
        {
            self.run(&["reset", "-q"], None)?;
            // A sparse checkout's reset flags what it leaves out.
            self.unflag()?;
            entries = self.status()?;
        }
        let (mut new, mut changed, mut edits) = (Vec::new(), Vec::new(), Vec::new());
        for (state, path) in &entries {
            if let Some(folder) = path.strip_suffix('/') {
                // An ignored folder, or a repository.
                if Store::holds_owned(folder) {
                    if state != "!!" {
                        return Err(StoreError::Repository {
                            path: self.root.join(folder),
                        });
                    }
                    self.inside(folder, &mut new)?;
                }
            } else if self.stands_in(path) {
                if state == "??" || state == "!!" {
                    &mut new
                } else {
                    &mut changed
                }
                .push(path.clone());
            } else if state != "!!" {
                edits.push(path.clone());
            }
        }
        // A folder replaced by a link is restored whole.
        let replaced: Vec<String> = new
            .iter()
            .filter(|link| entries.iter().any(|(_, path)| path.starts_with(&format!("{link}/"))))
            .cloned()
            .collect();
        for path in &changed {
            self.report_dropped(path)?;
        }
        for path in &new {
            tracing::warn!(%path, "co-store: dropped a file no co write committed");
            match fs::remove_file(self.writable(path)?) {
                Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(self.io(path, e)),
                _ => {}
            }
        }
        if !changed.is_empty() || !replaced.is_empty() {
            let paths: Vec<String> = changed.iter().chain(&replaced).cloned().collect();
            self.run(&["checkout", "-q", "HEAD"], Some(&paths))?;
        }
        Ok(edits
            .into_iter()
            .filter(|path| !replaced.iter().any(|link| path.starts_with(&format!("{link}/"))))
            .collect())
    }

    /// Each path that is not as in the last commit, after git's two letters: the index's state and the file's.
    fn status(&self) -> Result<Vec<(String, String)>, StoreError> {
        let raw = self.run(
            &[
                "status",
                "--porcelain",
                "-z",
                "--untracked-files=all",
                "--ignored=matching",
                "--no-renames",
            ],
            None,
        )?;
        let entries: Vec<&str> = raw.split('\0').collect();
        Ok(entries[..entries.len().saturating_sub(1)]
            .iter()
            .filter_map(|entry| Some((entry.get(..2)?.to_owned(), entry.get(3..)?.to_owned())))
            .collect())
    }

    /// Whether `path` is a task folder, its `threads`, or a file only co writes.
    fn holds_owned(path: &str) -> bool {
        let folded = path.fold();
        let parts: Vec<&str> = folded.split('/').collect();
        parts.len() == 1 || parts[1..] == ["threads"] || Store::owned(path)
    }

    /// Whether a reader takes `path` for what co wrote: it has an owned file's name, or is a link to a folder of them.
    fn stands_in(&self, path: &str) -> bool {
        Store::owned(path) || self.root.join(path).is_symlink() && Store::holds_owned(path)
    }

    /// The files that stand in for co's own in an ignored folder, which git lists as one entry.
    fn inside(&self, ignored: &str, found: &mut Vec<String>) -> Result<(), StoreError> {
        let entries = fs::read_dir(self.root.join(ignored)).map_err(|e| self.io(ignored, e))?;
        for entry in entries {
            let entry = entry.map_err(|e| self.io(ignored, e))?;
            let path = format!("{ignored}/{}", entry.file_name().to_string_lossy());
            let kind = entry.file_type().map_err(|e| self.io(&path, e))?;
            if kind.is_dir() {
                if Store::holds_owned(&path) {
                    self.inside(&path, found)?;
                }
            } else if self.stands_in(&path) {
                found.push(path);
            }
        }
        Ok(())
    }

    /// Clears the index flags that keep git from seeing a change to a file.
    fn unflag(&self) -> Result<(), StoreError> {
        let listed = self.run(&["ls-files", "-v", "-z"], None)?;
        let flagged: Vec<&str> = listed
            .split('\0')
            .filter(|entry| entry.starts_with('S') || entry.starts_with(|c: char| c.is_lowercase()))
            .filter_map(|entry| entry.get(2..))
            .collect();
        if flagged.is_empty() {
            return Ok(());
        }
        for flag in ["--no-skip-worktree", "--no-assume-unchanged"] {
            let mut args = vec!["update-index", flag, "--"];
            args.extend(&flagged);
            self.run(&args, None)?;
        }
        Ok(())
    }

    /// Names the first line of an uncommitted change co is about to drop: a cut write or a forged edit.
    fn report_dropped(&self, path: &str) -> Result<(), StoreError> {
        let mut line = 0;
        for text in self.run(&["diff", "-U0", "HEAD", "--", path], None)?.lines() {
            if let Some(hunk) = text.strip_prefix("@@ -") {
                let start = hunk.split_whitespace().nth(1).and_then(|added| added.strip_prefix('+'));
                if let Some(number) = start.and_then(|s| s.split(',').next()).and_then(|n| n.parse().ok()) {
                    line = number;
                }
            } else if let Some(added) = text.strip_prefix('+')
                && !text.starts_with("+++")
            {
                let shown: String = added.chars().take(80).collect();
                tracing::warn!(%path, line, %shown, "co-store: dropped a change no co write committed");
                return Ok(());
            }
        }
        tracing::warn!(%path, "co-store: dropped a change no co write committed");
        Ok(())
    }

    /// git in the store's work tree, holding the store lock while this thread's write holds it.
    fn run(&self, args: &[&str], paths: Option<&[String]>) -> Result<String, RunError> {
        let held = self
            .writing()
            .get(&thread::current().id())
            .and_then(Option::as_ref)
            .map(File::try_clone);
        let held = held.transpose().map_err(|source| RunError::Spawn {
            program: "git".to_owned(),
            source,
        })?;
        self.git_in(&self.root).holding(held).run(args, paths)
    }

    /// Each thread's write in progress; a thread that panicked mid-write left no write to keep.
    fn writing(&self) -> MutexGuard<'_, HashMap<ThreadId, Option<File>>> {
        self.writing.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// git in `cwd`.
    fn git_in<'a>(&'a self, cwd: &'a Path) -> Git<'a> {
        Git::new(&*self.process, cwd)
    }

    /// Appends to a file of the store.
    fn append_bytes(&self, path: &str, data: &[u8]) -> Result<(), StoreError> {
        OnDisk(&self.writable(path)?).append(data).map_err(|e| self.io(path, e))
    }

    /// Writes a file of the store whole.
    fn replace(&self, path: &str, data: &[u8]) -> Result<(), StoreError> {
        OnDisk(&self.writable(path)?)
            .replace(data)
            .map_err(|e| self.io(path, e))
    }

    /// The file of the store at `path`, to write: refused on a copy when it lands in the company's store beside it.
    fn writable(&self, path: &str) -> Result<PathBuf, StoreError> {
        let file = self.root.join(path);
        match self.beside.is_some_and(|live| live.holds(&file)) {
            true => Err(StoreError::IntoLive { path: file }),
            false => Ok(file),
        }
    }

    /// `task_id` when it is spelt as task folders are (`T-` and at least four digits); else no task. A disk that ignores
    /// case, the Mac's, opens `t-0001` as T-0001's folder, so a lookup under another spelling would read or write
    /// T-0001 under a name it never had.
    fn spelt<'a>(&self, task_id: &'a str) -> Result<&'a str, StoreError> {
        if Task::is_id(task_id) {
            return Ok(task_id);
        }
        Err(StoreError::NoTask {
            task: task_id.to_owned(),
            root: self.root.clone(),
        })
    }

    fn io(&self, path: &str, source: io::Error) -> StoreError {
        StoreError::Io {
            path: self.root.join(path),
            source,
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
        Some((head, tail)) => part.len() >= head.len() + tail.len() && part.starts_with(head) && part.ends_with(tail),
    }
}
