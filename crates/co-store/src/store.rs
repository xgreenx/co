//! The task store: task folders and logs under one root. The company's store is git-backed: `.tasks/` in the main
//! checkout holds the `tasks` branch, as a work tree of the checkout's repository or with one of its own, and each write
//! is one commit there, with no network; `co publish` publishes the commits.

mod commit;
mod copy;
mod files;
mod git;
mod guard;
mod handed;
mod hold;
mod journal;
mod live;
mod logs;
mod mark;
mod plans;
mod query;
mod repository;
mod settle;
mod snapshot;
mod tasks;
mod turn;
mod write;
mod writing;

use std::{
    collections::{
        BTreeMap,
        HashMap,
    },
    fmt,
    fs::{
        self,
        File,
        OpenOptions,
    },
    io::{
        self,
        Write as _,
    },
    panic::resume_unwind,
    path::{
        Path,
        PathBuf,
    },
    str::Utf8Error,
    sync::{
        Arc,
        Mutex,
        MutexGuard,
        OnceLock,
    },
    thread::{
        self,
        ThreadId,
    },
    time::Duration,
};

use co_core::{
    Clock,
    CommandRunner,
    Done,
    Env,
    FileStamp,
    GitDir,
    IfThere as _,
    Refuses,
    RunError,
    System,
    SystemClock,
    Whole as _,
    company::remote,
};
use co_sys::Used;
use jiff::Timestamp;
use thiserror::Error;

use crate::{
    index::Index,
    order::Orders,
    plan::Plan,
    roster::Roster,
    steps::RowSteps,
    task::Task,
};

pub use guard::REPAIR;
pub use handed::{
    Hand,
    Handed,
    NotOurs,
    Way,
};
pub use journal::{
    JOURNAL,
    JOURNAL_LIMIT,
};
pub use live::LiveStore;
pub use mark::MARK;
pub use repository::Moved;
pub use snapshot::Snapshot;
use tasks::Followed;
pub use tasks::Writer;
pub use write::Write;
pub use writing::Store;

use files::{
    Blob,
    OnDisk,
};
use git::Git;
use handed::Seen;
use logs::Number;
use plans::Plans;

/// The folder of the message log, outside every task.
pub const MESSAGES: &str = "messages";
/// A log's current file: a task's whole log, the message log's newest lines.
pub const CURRENT: &str = "events.jsonl";
/// The branch the store's work tree holds.
pub const BRANCH: &str = "tasks";
/// A write adds the whole current log to git, so a message log or a task's past this many bytes becomes an older one.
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
/// Why the store refused or failed a read or a write.
#[derive(Debug, Error)]
pub enum StoreError {
    /// A row is no line of its log.
    #[error("a row of {folder} is no line of its log, so nothing was written: {source}")]
    Unwritten {
        /// The log's folder.
        folder: &'static str,
        /// Why.
        source: serde_json::Error,
    },
    /// A closed part of a task's log went while the log was read.
    #[error("{path} is gone, a part of its task's log: run the command again")]
    NoPart {
        /// The part.
        path: String,
    },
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
    #[error(
        "nothing may write the company's tasks: `[store] writer` in build/approvals.toml is missing"
    )]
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
    /// The store's work tree is gone from its checkout while git still has its branch
    /// or its entry, and a read of a file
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
    /// The store is gone with the repository that lay in it.
    #[error(
        "the repository of the task store {root} is gone. Look for it first: it may only have been moved. Else put what is left of \
         that folder aside, never delete it: `git clone --branch {branch} <the company's repository> {root}` in the main checkout \
         brings back what was published, and `{note}` there holds all up to the move",
        branch = BRANCH,
        note = repository::MOVED,
        root = root.display()
    )]
    GoneWhole {
        /// The store.
        root: PathBuf,
    },
    /// The store's folder holds a repository that the checkout has no note of, so nothing says which record is the store's.
    #[error(
        "the task store {} has a repository of its own, and the checkout no note of it, `{note}`: nothing is read from either. A \
         team lead or the manager looks who took the note out; `co task repository own` lays it again, once no branch \
         `{branch}` stands in the checkout beside it",
        root.display(),
        branch = BRANCH
    )]
    Unnoted {
        /// The store.
        root: PathBuf,
        /// The ref that is missing.
        note: &'static str,
    },
    /// Commits that the last pushes did not bring to origin would lie in the store's folder alone.
    #[error(
        "{0}: the last pushes failed, so the task store stays where it is. `co publish` pushes, its log says why one fails; then \
         run this again"
    )]
    Late(Unpublished),
    /// A fetch between the checkout's repository and the store's own left a ref behind.
    #[error("{} did not get {name} at {commit}: the task store stays where it was", to.display())]
    NotBrought {
        /// The ref.
        name: String,
        /// Its commit in the other repository.
        commit: String,
        /// The repository that lacks it.
        to: PathBuf,
    },
    /// The folder around the store holds no repository that the store was a branch of.
    #[error(
        "{} is no checkout whose repository held the task store {}: there is nowhere to take it",
        checkout.display(),
        root.display()
    )]
    NeverShared {
        /// The store.
        root: PathBuf,
        /// The folder around it.
        checkout: PathBuf,
    },
    /// A log's files were renamed or rewritten at each read of them.
    #[error("{}: its log files change faster than they can be read", log.display())]
    Churning {
        /// The log's folder.
        log: PathBuf,
    },
    /// The store's `.git` names the work tree of another folder.
    #[error(
        "{}'s .git belongs to the task store at {}: nothing is written here. Make a copy of the store with `co task copy \
         <folder>`",
        root.display(),
        store.display()
    )]
    Borrowed {
        /// This folder.
        root: PathBuf,
        /// The folder git keeps the work tree for.
        store: PathBuf,
    },
    /// The branch's head is a commit co did not make that took what co wrote.
    #[error(
        "the task store's branch is at {head}, by {author}, which co did not make, and {path} lost what it held at \
         {mark}, co's last commit: nothing is written until the manager puts the branch back (`git log {mark}..{head}` \
         shows what came), or keeps it by `git update-ref {MARK} {head}`"
    )]
    Foreign {
        /// The branch's head.
        head: String,
        /// Who wrote it.
        author: String,
        /// The first file that lost what it held.
        path: String,
        /// co's last commit.
        mark: String,
    },
    /// A copy of the store would go where something already is.
    #[error("{} holds files: a copy of the task store goes into a missing or empty folder", path.display())]
    CopyOnto {
        /// The folder.
        path: PathBuf,
    },
    /// A store that is a plain folder has no commit to copy.
    #[error("{} is no branch of git: only a store on its branch is copied", root.display())]
    NoBranch {
        /// The store.
        root: PathBuf,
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
    /// A file that a write was decided from changed at each try.
    #[error(
        "{path} changes faster than this write can be decided from it: nothing was written, run the command again"
    )]
    Moving {
        /// The file.
        path: String,
    },
    /// Nobody knows whether a write that was handed over is kept.
    #[error("{0}: look whether the write stands before you give it again")]
    Unheard(String),
    /// The one who applies the writes did not take this one.
    #[error("the write was not taken: {0}")]
    NotTaken(String),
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
    #[error(
        "a write began inside another one: the inner part takes the outer one's `Write`"
    )]
    Nested,
    /// git failed or ran past its deadline.
    #[error(transparent)]
    Git(#[from] RunError),
    /// git failed during the commit, and what HEAD holds could not be read: the write may stand, and its files stay as
    /// written. Whoever tries it again reads first.
    #[error(
        "the write may stand, so read before writing it again: git failed ({failed}) and HEAD did not read ({unread})"
    )]
    MayStand {
        /// How the commit failed.
        failed: Arc<StoreError>,
        /// How the read of HEAD failed.
        unread: Arc<StoreError>,
    },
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
    /// This program may not write the store by itself, as under a lock that keeps the records.
    #[error(
        "{} is kept from this command, so nothing was written. The manager writes the store past the daemon; a team lead does \
         only where the manager can't, after `co lock off`, which opens the lock for everybody until `co lock on`",
        path.display()
    )]
    Kept {
        /// The file that it may not write.
        path: PathBuf,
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

impl Refuses for StoreError {}

impl StoreError {
    /// The file or folder at `path` could not be read or written.
    fn io_at(path: &Path, source: io::Error) -> StoreError {
        StoreError::Io {
            path: path.to_path_buf(),
            source,
        }
    }
}

/// Which checkout may write a store, if any: two clones that both wrote a git-backed one would give out the same ids.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Writers {
    /// Any checkout, as for a store of one test.
    Any,
    /// The checkout the approvals name; none when they name none, and then nothing writes.
    Only(Option<PathBuf>),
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

/// What was read of a file, with how the file stood just before; no stamp where there was none.
type Kept<T> = (Option<FileStamp>, Arc<T>);

/// Task folders under one root, open to read. It writes no task and becomes no [`Store`], so whoever holds one
/// needs none of the settings a write is checked with:
///
/// ```compile_fail,E0599
/// use co_store::store::{ReadStore, StoreError};
///
/// fn write(store: &ReadStore) {
///     store.log("reminders", "reminder", |_| Ok::<_, StoreError>(Vec::new())).ok();
/// }
/// ```
pub struct ReadStore {
    root: PathBuf,
    git: bool,
    process: Arc<dyn CommandRunner + Send + Sync>,
    /// What tells the time an event records.
    clock: Arc<dyn Clock + Send + Sync>,
    /// Each thread's write in progress, with the store lock once it holds it, for the git that a write runs.
    writing: Mutex<HashMap<ThreadId, Option<File>>>,
    /// Every task, as the last ask for all of them found it.
    index: Mutex<Arc<Index>>,
    /// Whether every write of the store goes through this program: another one holds the lock, whose number then moves.
    /// Such a store hands no write over, so a read that the index answers alone notes nothing for a hand-over.
    applied: bool,
    /// How the store stood when the index last looked at each log, where `applied`.
    followed: Mutex<Option<Followed>>,
    /// Whether this store laid its branch's guard, once at its first write.
    guarded: OnceLock<()>,
    /// Who its commits are by, from the user's own git settings.
    identity: OnceLock<Vec<(&'static str, String)>>,
    /// The same as a commit names them, `<name> <<address>>`.
    committer: OnceLock<String>,
    /// Every plan as last committed, as the last ask for one found it.
    plans: Mutex<Arc<Plans>>,
    /// The roster, as the last ask for it found it, with how its file stood just before.
    roster: Mutex<Option<Kept<Roster>>>,
    /// Each task's plan as its file held it at the last ask, by the task's id, with how the file stood just before.
    read_plans: Mutex<HashMap<String, Option<Kept<Plan>>>>,
    /// The steps of each task's rows, kept the same way.
    read_steps: Mutex<HashMap<String, Option<Kept<RowSteps>>>>,
    /// The orders that work is offered in, kept the same way.
    read_orders: Mutex<Option<Kept<Orders>>>,
    /// What each thread that decides a write to hand over read so far.
    seen: Mutex<HashMap<ThreadId, Seen>>,
    /// When the first commit of a line was made, by its file and the line: a later commit changes nothing of it.
    lines_added: Mutex<HashMap<(String, String), Timestamp>>,
}

impl fmt::Debug for ReadStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ReadStore")
            .field("root", &self.root)
            .field("git", &self.git)
            .finish_non_exhaustive()
    }
}

impl AsRef<ReadStore> for ReadStore {
    fn as_ref(&self) -> &ReadStore {
        self
    }
}

impl ReadStore {
    /// A plain folder of tasks, no git.
    pub fn folder(root: impl Into<PathBuf>) -> ReadStore {
        ReadStore {
            root: root.into(),
            git: false,
            process: Arc::new(System::default()),
            clock: Arc::new(SystemClock),
            writing: Mutex::default(),
            index: Mutex::default(),
            applied: false,
            followed: Mutex::default(),
            guarded: OnceLock::new(),
            identity: OnceLock::new(),
            committer: OnceLock::new(),
            plans: Mutex::default(),
            roster: Mutex::default(),
            read_plans: Mutex::default(),
            read_steps: Mutex::default(),
            read_orders: Mutex::default(),
            seen: Mutex::default(),
            lines_added: Mutex::default(),
        }
    }

    /// The `tasks` branch's work tree at `root`, its git run by `process`.
    pub fn branch(
        root: impl Into<PathBuf>,
        process: impl CommandRunner + Send + Sync + 'static,
    ) -> ReadStore {
        ReadStore {
            git: true,
            process: Arc::new(process),
            ..ReadStore::folder(root)
        }
    }

    /// The company's store in the main checkout `main`, which reads without the approvals.
    pub fn company(
        main: &Path,
        process: impl CommandRunner + Send + Sync + 'static,
    ) -> ReadStore {
        ReadStore::branch(Store::company_folder(main), process)
    }

    /// This store with its times told by `clock`.
    pub fn with_clock(self, clock: impl Clock + Send + Sync + 'static) -> ReadStore {
        ReadStore {
            clock: Arc::new(clock),
            ..self
        }
    }

    /// Now, as the store's clock tells it for each event.
    pub fn now(&self) -> Timestamp {
        self.clock.now()
    }

    /// Its folder.
    pub fn root(&self) -> &Path {
        &self.root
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

    /// The file of the store at `path`.
    pub(crate) fn on_disk<'p, P>(&'p self, path: &'p P) -> OnDisk<'p>
    where
        P: AsRef<Path> + ?Sized,
    {
        OnDisk {
            root: &self.root,
            path: path.as_ref(),
        }
    }

    /// A regular file's content: git lists no named pipe, so nothing drops one, and a link's target is not ours. No
    /// file is read as absent from a store that is gone.
    pub fn disk(&self, path: &str) -> Result<Option<Vec<u8>>, StoreError> {
        self.see(path)?;
        let content = self
            .on_disk(path)
            .read()
            .map_err(|source| self.io(path, source))?;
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
        let listed = self.run(
            &["ls-tree", "-z", commit, "--", &format!("{folder}/")],
            None,
        )?;
        let prefix = format!("{folder}/");
        let mut older = Vec::new();
        let mut current = None;
        for (meta, path) in listed
            .split('\0')
            .filter_map(|entry| entry.split_once('\t'))
        {
            // A regular file of the folder itself, as the older files on disk are: no link, no folder.
            let mut kind = meta.split(' ');
            let regular = matches!(
                (kind.next(), kind.next()),
                (Some("100644" | "100755"), Some("blob"))
            );
            let Some(name) = path
                .strip_prefix(&prefix)
                .filter(|name| regular && !name.contains('/'))
            else {
                continue;
            };
            if name == CURRENT {
                current = Some(name);
            } else if folder == MESSAGES && name.ends_with(".jsonl") {
                older.push(name);
            }
        }
        older.sort_by(|a, b| Number::oldest_first(a.as_ref(), b.as_ref()));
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
    /// starts the read again, [`ReadStore::uncrossed`] bounding how often.
    fn read_log_through(
        &self,
        folder: &str,
        read: impl Fn(&str) -> Result<Option<Vec<u8>>, StoreError>,
    ) -> Result<String, StoreError> {
        let path = format!("{folder}/{CURRENT}");
        self.uncrossed(folder, || {
            let found = read(&path)?;
            let current = String::from_utf8_lossy(found.as_deref().unwrap_or_default())
                .into_owned();
            if folder != MESSAGES {
                return Ok(Some(current));
            }
            let Some(names) = self.older(folder)? else {
                return Ok(None);
            };
            let mut older = Vec::new();
            for name in names {
                let file = Path::new(folder).join(name);
                let read = self.on_disk(&file).read();
                older.push(read.map_err(|source| StoreError::Io {
                    path: self.root.join(&file),
                    source,
                })?);
            }
            if older.iter().any(Option::is_none)
                || found.is_none() && read(&path)?.is_some()
            {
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
    pub fn message_bytes(&self) -> Result<u64, StoreError> {
        let folder = self.root.join(MESSAGES);
        let unread = |source| StoreError::Io {
            path: folder.clone(),
            source,
        };
        let Some(entries) = fs::read_dir(&folder).if_there().map_err(unread)? else {
            return Ok(0);
        };
        let mut bytes = 0;
        for entry in entries {
            let entry = entry.map_err(unread)?;
            if !entry.file_name().as_encoded_bytes().ends_with(b".jsonl") {
                continue;
            }
            let info = fs::metadata(entry.path()).if_there().map_err(unread)?;
            bytes += info
                .filter(fs::Metadata::is_file)
                .map_or(0, |info| info.len());
        }
        Ok(bytes)
    }

    /// What origin's branch, as this clone last saw it, does not have yet; none when it has everything, and in a company
    /// without a remote.
    pub fn unpublished(&self) -> Result<Option<Unpublished>, StoreError> {
        if !remote() || !self.git || !self.present()? {
            return Ok(None);
        }
        if self.is_published() {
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

    /// Whether the files of both refs name one commit. A ref that no file tells of leaves it to git.
    fn is_published(&self) -> bool {
        let refs = GitDir::of(&self.root)
            .and_then(|git| git.commit(HEADS).zip(git.commit(SEEN)));
        refs.is_some_and(|(own, seen)| own == seen)
    }

    /// git in the store's work tree with `env` alone, however it ended, holding no store lock: the publisher's.
    pub(crate) fn git_as(&self, env: Env, args: &[&str]) -> Result<Done, RunError> {
        self.git_in(&self.root).with_env(env).ask(args)
    }

    /// The checkout whose `.tasks` this store is.
    fn checkout(&self) -> PathBuf {
        self.root
            .parent()
            .map_or_else(|| PathBuf::from("/"), Path::to_path_buf)
    }

    /// Whether the store's work tree stands: only "not found" means that it does not, so a store this process may not
    /// read is an error.
    fn present(&self) -> Result<bool, StoreError> {
        self.root
            .join(".git")
            .try_exists()
            .map_err(|e| self.io(".git", e))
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
        if self.moved()? {
            return Err(StoreError::GoneWhole {
                root: self.root.clone(),
            });
        }
        let main = self.checkout();
        let local = self.has(HEADS)?;
        if !local && !self.seen()? {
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
        let done = self.git_in(&self.checkout()).ask(&[
            "rev-parse",
            "--verify",
            "--quiet",
            reference,
        ])?;
        Ok(done.succeeded())
    }

    /// Whether the checkout has origin's branch of the store; it counts for nothing in a company without a remote.
    fn seen(&self) -> Result<bool, StoreError> {
        Ok(remote() && self.has(SEEN)?)
    }

    /// Whether there is a store whose work tree is absent: its branch, here or as origin's was last seen, outlives the
    /// entry git keeps of the work tree.
    fn stood(&self) -> Result<bool, StoreError> {
        Ok(self.has(HEADS)? || self.seen()? || self.moved()? || self.trees()?.own)
    }

    /// The error of a read once this store's work tree is gone.
    fn gone(&self) -> StoreError {
        let root = self.root.clone();
        match self.moved() {
            Ok(true) => StoreError::GoneWhole { root },
            Ok(false) => StoreError::Gone { root },
            Err(error) => error,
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
            let path = fields
                .next()
                .and_then(|field| field.strip_prefix("worktree "));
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
        if !self.present()? && self.moved()? {
            return Err(self.gone());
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

    /// The git folder that holds the branches, which the main checkout shares with its work trees. The files of a store
    /// that stands name it, so a write under the store's lock starts no git for it; before that the checkout does.
    pub(crate) fn common_dir(&self) -> Result<PathBuf, StoreError> {
        if !self.present()? {
            return Ok(GitDir::shared(&self.checkout(), &*self.process)?);
        }
        let own = self.git_folder()?;
        let named = fs::read_to_string(own.join("commondir")).if_there();
        let named = named.map_err(|e| self.io(".git", e))?;
        Ok(named.map_or(own.clone(), |named| own.join(named.trim())))
    }

    /// Keeps the store's folder out of the main checkout's own changes, on a line of its own.
    fn exclude(&self) -> Result<(), StoreError> {
        let exclude = self.common_dir()?.join("info").join("exclude");
        let entry = format!(
            "/{}/",
            self.root.file_name().unwrap_or_default().to_string_lossy()
        );
        let io = |e| StoreError::Io {
            path: exclude.clone(),
            source: e,
        };
        let text = fs::read(&exclude)
            .if_there()
            .map_err(io)?
            .unwrap_or_default();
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

    /// Refuses where this program may not write the store's repository, before a write by itself that would stop halfway.
    pub fn writes_itself(&self) -> Result<(), StoreError> {
        if !self.git {
            return Ok(());
        }
        let path = self.git_folder()?.join("HEAD");
        match File::options().append(true).open(&path) {
            Ok(_) => Ok(()),
            Err(why) if why.kind() == io::ErrorKind::PermissionDenied => {
                Err(StoreError::Kept { path })
            }
            Err(source) => Err(StoreError::Io { path, source }),
        }
    }

    /// Where git keeps this store's `HEAD`: a work tree's `.git` is a file that names it.
    pub(crate) fn git_folder(&self) -> Result<PathBuf, StoreError> {
        let link = self.root.join(".git");
        if link.is_dir() {
            return Ok(link);
        }
        let named = fs::read_to_string(&link).map_err(|e| self.io(".git", e))?;
        Ok(self.root.join(
            named
                .trim()
                .strip_prefix("gitdir:")
                .unwrap_or(named.trim())
                .trim(),
        ))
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
                let [_, mode, before, after, _] =
                    entry.split_whitespace().collect::<Vec<_>>()[..]
                else {
                    return None;
                };
                let after =
                    matches!(mode, "100644" | "000000").then(|| Blob::from(after));
                Some(((*path).to_owned(), (Blob::from(before), after)))
            })
            .collect())
    }

    /// git in the store's work tree, holding the store lock while this thread's write holds it.
    fn run(&self, args: &[&str], paths: Option<&[String]>) -> Result<String, RunError> {
        self.git_in(&self.root)
            .holding(self.held()?)
            .run(args, paths)
    }

    /// The answers to `questions`, each a git that only reads, all asked at the same time in the store's work tree: each
    /// holds the store lock as [`ReadStore::run`]'s does where this thread's write holds it, and all have ended once this
    /// returns.
    fn ask_at_once<const N: usize>(
        &self,
        questions: [&[&str]; N],
    ) -> [Result<String, RunError>; N] {
        thread::scope(|scope| {
            let asked = questions.map(|args| {
                // A thread of its own has no write, so it finds no lock.
                let held = self.held()?;
                thread::Builder::new()
                    .spawn_scoped(scope, move || {
                        let answer =
                            self.git_in(&self.root).holding(held).run(args, None);
                        (answer, Used::so_far())
                    })
                    .map_err(ReadStore::no_git)
            });
            asked.map(|asked| {
                let (answer, used) =
                    asked?.join().unwrap_or_else(|panic| resume_unwind(panic));
                Used::takes_on(used);
                answer
            })
        })
    }

    /// The store lock again, where this thread's write holds it.
    fn held(&self) -> Result<Option<File>, RunError> {
        let writing = self.writing();
        let held = writing
            .get(&thread::current().id())
            .and_then(Option::as_ref);
        held.map(File::try_clone)
            .transpose()
            .map_err(ReadStore::no_git)
    }

    fn no_git(source: io::Error) -> RunError {
        RunError::Spawn {
            program: "git".to_owned(),
            source,
        }
    }

    /// Each thread's write in progress; a thread that panicked mid-write left no write to keep.
    fn writing(&self) -> MutexGuard<'_, HashMap<ThreadId, Option<File>>> {
        self.writing.lock().whole()
    }

    /// git in `cwd`.
    fn git_in<'a>(&'a self, cwd: &'a Path) -> Git<'a> {
        Git::new(&*self.process, cwd)
    }

    /// `task_id` when it is spelt as task folders are (`T-` and at least four digits);
    /// else no task. A disk that ignores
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
