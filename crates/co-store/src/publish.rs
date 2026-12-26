//! The task store's commits on origin's branch. A [`Publisher`] pushes what origin lacks as the company's App,
//! outside the store lock, in parts when the backlog is long. It stops while origin's branch holds commits the store
//! does not, until somebody merged them (build/task-folder.md, "A refused publish"). Each write that leaves commits
//! unpublished starts one through [`Spawn`]; it lives only while a backlog or a failed push does.

use std::{
    collections::BTreeMap,
    ffi::OsString,
    fmt,
    fs::{
        self,
        OpenOptions,
    },
    io,
    path::{
        Path,
        PathBuf,
    },
    process::{
        Child,
        Command,
        Stdio,
    },
    thread,
    time::{
        Duration,
        Instant,
        SystemTime,
    },
};

use co_core::{
    Done,
    Env,
    Home,
    IfThere as _,
    OneLine as _,
    Routing,
    RunError,
    company::OWNER,
    daemon::StoreId,
};
use co_github::{
    Ancestry,
    Holds,
};
use co_sys::{
    FileLock,
    NewSession,
};
use jiff::Timestamp;
use serde::{
    Deserialize,
    Serialize,
};
use thiserror::Error;

use crate::{
    origin::{
        Origin,
        OriginError,
        REWRITES,
    },
    store::{
        HEADS,
        ReadStore,
        SEEN,
        Store,
        StoreError,
        UNSEEN,
        Unpublished,
    },
};

/// One push carries at most this many commits: a push given up on sends nothing, and 300 commits took 13 s.
pub const AT_ONCE: usize = 500;
/// The writes of this long after a push go together in the next one. A write waits no longer for its push, so it stays
/// below [`UNPUBLISHED`].
pub const TOGETHER: Duration = Duration::from_secs(30);
/// A write and the table of the tasks say what is unpublished once the oldest of it has waited this long.
pub const UNPUBLISHED: Duration = Duration::from_secs(60);
/// The upkeep runs once in this many pushes: until then a log opens the few commits that the commit-graph lacks.
pub const UPKEEP_EACH: u64 = 20;
/// A failed push is tried again this long after it, or at the next write, whichever comes first.
pub const RETRY: Duration = Duration::from_secs(30);
/// The managers hear of pushes that failed once the oldest unpublished commit waited this long.
pub const LATE: Duration = Duration::from_secs(600);
/// The command a [`Spawn`] starts.
pub const COMMAND: &str = "publish";
/// The publisher's log.
const LOG: &str = "publish.log";
/// How a push names origin's branch holding commits this clone does not: `!<tab><from>:refs/heads/tasks<tab>[rejected]
/// (…)`. `[remote rejected]` is the server's own refusal, which may pass.
const REJECTED: &str = "[rejected]";
/// The publishers' lock in the store's git folder: one pushes at a time.
const LOCK: &str = "co-publish.lock";
/// The file beside the lock that is written at each push: when it was tells the last push, and it holds how many there
/// were.
const PUSHES: &str = "co-publish.pushes";
/// The variable git counts its settings from the environment by; without it a push goes as whoever runs it.
pub const CONFIG_COUNT: &str = "GIT_CONFIG_COUNT";
/// The prefix of the `n`th setting's key, git reading only those below [`CONFIG_COUNT`].
pub const CONFIG_KEY: &str = "GIT_CONFIG_KEY_";
/// The prefix of the `n`th setting's value, git reading only those below [`CONFIG_COUNT`].
pub const CONFIG_VALUE: &str = "GIT_CONFIG_VALUE_";
/// The credential helper every URL takes: set empty, it drops the helpers the system's and the user's git settings
/// named, the owner's keychain among them.
const HELPER: &str = "credential.helper";
/// The one other variable the App's settings may set: git asks no terminal for a password.
const TERMINAL_PROMPT: &str = "GIT_TERMINAL_PROMPT";
/// The variable the shell reads the helper's `$HOME` against, and `co gh-app` the App key's `~`.
const HOME: &str = "HOME";
/// The programs git asks a password of once the helpers gave none: the caller's, a member's terminal or the owner's.
const ASKPASS: [&str; 2] = ["GIT_ASKPASS", "SSH_ASKPASS"];
/// The most of a failed push's words one log line keeps.
const SAID: usize = 300;
/// The store's upkeep after a push, in order.
///
/// - The commit-graph gains the new commits with their changed-path filters, which let a path-limited log of the
///   store (`co needs`' questions, a plan's last write) skip each commit that left the path alone: 2.4 s to 0.14 s
///   over 163,000 commits. It writes only the new commits, in 0.03 s. A graph written before holds no filters for its
///   own commits; the next gc rewrites it whole with filters for every commit, since it keeps the ones it finds.
/// - git's own maintenance where due. Run last, a gc it detaches finds the graph's lock free.
const UPKEEP: [&[&str]; 2] = [
    &[
        "commit-graph",
        "write",
        "--reachable",
        "--changed-paths",
        "--split",
        "--no-progress",
    ],
    &["maintenance", "run", "--auto", "--quiet"],
];

/// What `.claude/settings.json` holds that the publisher reads: the environment Claude Code gives each session.
#[derive(Deserialize)]
struct Settings {
    #[serde(default)]
    env: BTreeMap<String, String>,
}

/// The git settings by which a push goes as the company's App: the `GIT_*` entries of the main checkout's
/// `.claude/settings.json`, which launchd gives nobody, and the home their helper was found under. Its values are
/// never logged or printed.
#[derive(Clone)]
pub struct AppLogin {
    vars: BTreeMap<String, String>,
    home: PathBuf,
}

/// Its names alone: a value may name the App's key.
impl fmt::Debug for AppLogin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_set().entries(self.vars.keys()).finish()
    }
}

/// Why the App's git settings were not read: without them a push would go as the owner.
#[derive(Debug, Error)]
pub enum LoginError {
    /// The settings file did not read.
    #[error("{} did not read: {source}", path.display())]
    Read {
        /// The settings file.
        path: PathBuf,
        /// Why.
        #[source]
        source: io::Error,
    },
    /// The settings file is no JSON of settings.
    #[error("{} is no settings file: {source}", path.display())]
    Parse {
        /// The settings file.
        path: PathBuf,
        /// Why.
        #[source]
        source: serde_json::Error,
    },
    /// The settings name no git settings at all.
    #[error("{} names no git settings of the App ({CONFIG_COUNT}): a push would go as {OWNER}", path.display())]
    NoSettings {
        /// The settings file.
        path: PathBuf,
    },
    /// The count of git settings is no number.
    #[error("{} gives {CONFIG_COUNT} as no count of settings", path.display())]
    Count {
        /// The settings file.
        path: PathBuf,
    },
    /// A setting's key lies past the count: git ignores it, so the settings do not say what they seem to.
    #[error("{} names {name} past {CONFIG_COUNT}, which git ignores", path.display())]
    PastCount {
        /// The settings file.
        path: PathBuf,
        /// The variable past the count.
        name: String,
    },
    /// The git settings name no credential helper that runs a program.
    #[error("{} names no credential helper of the App: a push would go as {OWNER}", path.display())]
    NoHelper {
        /// The settings file.
        path: PathBuf,
    },
    /// No empty helper before the App's drops the system's and the user's helpers, which git asks first.
    #[error(
        "{} sets no empty {HELPER} before the App's helper: git would ask the system's and the user's helpers first, \
         and a push would go as {OWNER}",
        path.display()
    )]
    NoReset {
        /// The settings file.
        path: PathBuf,
    },
    /// Another helper than the App's would be asked after the reset.
    #[error("{} names another credential helper, {key}, beside the App's: a push could go as {OWNER}", path.display())]
    OtherHelper {
        /// The settings file.
        path: PathBuf,
        /// The other helper's key.
        key: String,
    },
    /// A git variable besides the counted settings, which git would read unchecked.
    #[error("{} sets {name}, which git would read beside the App's counted settings", path.display())]
    Unchecked {
        /// The settings file.
        path: PathBuf,
        /// The variable.
        name: String,
    },
    /// The helper's program is not there.
    #[error("the App's credential helper {} is no file: a push would fail or go as {OWNER}", program.display())]
    NoProgram {
        /// The program the helper runs.
        program: PathBuf,
    },
}

impl AppLogin {
    /// The App's git settings in the main checkout `checkout`, a helper path under `$HOME` or `~` read against
    /// `home`. Refused unless git, reading them in order, asks the App's helper alone: an empty `credential.helper`
    /// first, then the App's `!program`, a file, and no other helper; no setting past the count; and no git
    /// variable but the counted settings and [`TERMINAL_PROMPT`].
    pub fn of(checkout: &Path, home: &Path) -> Result<AppLogin, LoginError> {
        let path = checkout.join(".claude").join("settings.json");
        let text = fs::read(&path).map_err(|source| LoginError::Read {
            path: path.clone(),
            source,
        })?;
        let settings: Settings =
            serde_json::from_slice(&text).map_err(|source| LoginError::Parse {
                path: path.clone(),
                source,
            })?;
        let vars: BTreeMap<String, String> = settings
            .env
            .into_iter()
            .filter(|(name, _)| name.starts_with("GIT_"))
            .collect();
        tracing::debug!(names = ?vars.keys().collect::<Vec<_>>(), "co-store: the App's git settings");
        if let Some(name) = vars.keys().find(|name| {
            *name != CONFIG_COUNT
                && *name != TERMINAL_PROMPT
                && !name.starts_with(CONFIG_KEY)
                && !name.starts_with(CONFIG_VALUE)
        }) {
            return Err(LoginError::Unchecked {
                path,
                name: name.clone(),
            });
        }
        let count = vars
            .get(CONFIG_COUNT)
            .ok_or_else(|| LoginError::NoSettings { path: path.clone() })?;
        let count: usize = count
            .parse()
            .map_err(|_| LoginError::Count { path: path.clone() })?;
        if let Some(name) = vars
            .keys()
            .filter_map(|name| {
                name.strip_prefix(CONFIG_KEY)
                    .or_else(|| name.strip_prefix(CONFIG_VALUE))
                    .map(|n| (name, n))
            })
            .find(|(_, n)| n.parse::<usize>().map_or(true, |n| n >= count))
            .map(|(name, _)| name.clone())
        {
            return Err(LoginError::PastCount { path, name });
        }
        // Each credential helper git reads, in its order: the key and the value.
        let helpers: Vec<(ConfigKey, &str)> = (0..count)
            .filter_map(|n| {
                let key = ConfigKey::of(vars.get(&format!("{CONFIG_KEY}{n}"))?);
                let value = vars
                    .get(&format!("{CONFIG_VALUE}{n}"))
                    .map_or("", String::as_str);
                key.is_helper().then_some((key, value))
            })
            .collect();
        let Some(app) = helpers.iter().position(|(_, value)| value.starts_with('!'))
        else {
            return Err(LoginError::NoHelper { path });
        };
        let (app_key, app_value) = &helpers[app];
        let any_url = ConfigKey::of(HELPER);
        let reset = helpers[..app].iter().rposition(|(key, value)| {
            value.is_empty() && (*key == any_url || key == app_key)
        });
        let Some(reset) = reset else {
            return Err(LoginError::NoReset { path });
        };
        if let Some((key, _)) = helpers[reset..]
            .iter()
            .enumerate()
            .find(|(n, (_, value))| reset + n != app && !value.is_empty())
            .map(|(_, helper)| helper)
        {
            return Err(LoginError::OtherHelper {
                path,
                key: key.0.clone(),
            });
        }
        let program =
            AppLogin::program(app_value, home).ok_or(LoginError::NoHelper { path })?;
        if !program.is_file() {
            return Err(LoginError::NoProgram { program });
        }
        Ok(AppLogin {
            vars,
            home: home.to_owned(),
        })
    }

    /// The program a `!program args` helper runs through the shell, its `$HOME/` or `~/` read against `home`.
    fn program(helper: &str, home: &Path) -> Option<PathBuf> {
        let command = helper.strip_prefix('!')?;
        let program = match command.strip_prefix('"') {
            Some(quoted) => quoted.split('"').next()?,
            None => command.split_whitespace().next()?,
        };
        let under_home = program
            .strip_prefix("$HOME/")
            .or_else(|| program.strip_prefix("~/"));
        Some(under_home.map_or_else(|| PathBuf::from(program), |rest| home.join(rest)))
    }

    /// The environment of a git that pushes as the App: this process's for a repository, with no password asker, the
    /// App's settings, and `HOME` the home the helper was found under, whatever home the session that started the
    /// publisher has, such as a harness member's.
    fn env(&self) -> Env {
        let mut env = Env::current().real().for_repo();
        env.0
            .retain(|name, _| !ASKPASS.iter().any(|asker| name == asker));
        env.0.extend(
            self.vars
                .iter()
                .map(|(name, value)| (OsString::from(name), OsString::from(value))),
        );
        env.0
            .insert(OsString::from(HOME), self.home.clone().into_os_string());
        env
    }
}

/// A git setting's key as git compares it: section and variable in lower case, a subsection (a URL) as written.
#[derive(Debug, PartialEq, Eq)]
struct ConfigKey(String);

impl ConfigKey {
    fn of(key: &str) -> ConfigKey {
        match (key.split_once('.'), key.rsplit_once('.')) {
            (Some((section, _)), Some((head, variable)))
                if head.len() > section.len() =>
            {
                ConfigKey(format!(
                    "{}{}.{}",
                    section.to_lowercase(),
                    &head[section.len()..],
                    variable.to_lowercase()
                ))
            }
            _ => ConfigKey(key.to_lowercase()),
        }
    }

    /// A credential helper, for any URL or one.
    fn is_helper(&self) -> bool {
        self.0.starts_with("credential.") && self.0.ends_with(".helper")
    }
}

/// What the managers hear of a publish that stopped.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stall {
    /// Origin's branch holds commits the store does not, so nothing is pushed until somebody merged them.
    Refused,
    /// The pushes have failed since the oldest unpublished commit, more than [`LATE`] ago.
    Failing,
}

/// What one turn of the publisher did.
#[derive(Debug, PartialEq, Eq)]
pub enum Push {
    /// Origin's branch has every commit.
    Clean,
    /// A push landed; more may wait.
    Pushed,
    /// The push failed: `said` is its first words, and `waiting` what origin still lacks.
    Failed {
        /// What git said, on one line.
        said: String,
        /// What origin's branch lacks.
        waiting: Unpublished,
    },
    /// Origin's branch holds commits the store does not; `first` when this turn found it.
    Refused {
        /// Whether this turn's push was the one refused.
        first: bool,
    },
}

/// Why a turn did not finish.
#[derive(Debug, Error)]
pub enum PublishError {
    /// The store did not read.
    #[error(transparent)]
    Store(#[from] StoreError),
    /// The checkout's `origin` names another repository than the company's settings.
    #[error(transparent)]
    Origin(#[from] OriginError),
    /// git did not run.
    #[error(transparent)]
    Run(#[from] RunError),
    /// The publishers' lock did not open.
    #[error("the publishers' lock {} did not open: {source}", path.display())]
    Lock {
        /// The lock file.
        path: PathBuf,
        /// Why.
        #[source]
        source: io::Error,
    },
    /// The file that tells of the last push did not read or was not written.
    #[error("the publisher's count of pushes {}: {source}", path.display())]
    Pushes {
        /// The file.
        path: PathBuf,
        /// Why.
        #[source]
        source: io::Error,
    },
    /// Nothing would wake the publisher between turns: the kernel's listener stopped.
    #[error("the publisher cannot wait for the branch's next change: {0}")]
    Paused(#[source] io::Error),
}

/// The publishers' lock, held: while it lives, no other publisher pushes.
#[derive(Debug)]
pub struct Held {
    _lock: FileLock,
}

impl Held {
    /// The lock of the publishers of `store`, taken without waiting; none while a publisher holds it, which then owns
    /// the backlog.
    pub(crate) fn of(store: &ReadStore) -> Result<Option<Held>, PublishError> {
        let path = store.git_folder()?.join(LOCK);
        let lock = FileLock::try_open(&path)
            .map_err(|source| PublishError::Lock { path, source })?;
        Ok(lock.map(|lock| Held { _lock: lock }))
    }
}

/// What ended a wait of the publisher.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Woke {
    /// Something changed in the folder of the branch's ref.
    Changed,
    /// The time came that the wait was given.
    Due,
}

/// What the publisher waits on between turns: a deadline, the branch's next commit, or a hand merge.
pub trait Pause {
    /// Returns once the store's branch changes, or at `until` when one is given; an error when nothing would wake it.
    fn until_change(&mut self, until: Option<Instant>) -> io::Result<Woke>;
}

/// The pushes of a store so far.
#[derive(Clone, Copy, Debug, Default)]
struct Pushes {
    /// When the last one was.
    last: Option<SystemTime>,
    count: u64,
}

impl Pushes {
    /// How much of [`TOGETHER`] is left at `now`; none once it passed. A last push after `now`, as a clock set back
    /// leaves it, holds the next one no longer than that.
    fn left(&self, now: SystemTime) -> Option<Duration> {
        let since = now.duration_since(self.last?).unwrap_or_default();
        TOGETHER.checked_sub(since).filter(|left| !left.is_zero())
    }
}

/// Pushes the store's unpublished commits to origin's branch as the App.
pub struct Publisher<'s> {
    store: &'s Store,
    /// The words of the triage questions that each task's `status.md` shows.
    routing: &'s Routing,
    login: AppLogin,
    /// Where the pushes go.
    origin: Origin,
    /// Origin's branch as this clone saw it at a refused push; empty when the store lacked it then.
    refused: Option<String>,
    /// Whether the managers heard of the failing pushes since the oldest unpublished commit, by its time.
    told: Option<Timestamp>,
}

impl Store {
    /// Leaves each `status.md` where no push can start, as in a company without an App. The publishers' lock is held
    /// meanwhile, or the write would start the next publisher, and that one another; one at work leaves them itself.
    pub fn leave_unpushed_statuses(&self, routing: &Routing) -> Result<(), PublishError> {
        if let Some(_held) = Held::of(self)? {
            self.leave_statuses(routing)?;
        }
        Ok(())
    }
}

impl<'s> Publisher<'s> {
    /// The publisher of `store`, pushing to `origin` with `login`.
    pub fn new(
        store: &'s Store,
        routing: &'s Routing,
        login: AppLogin,
        origin: Origin,
    ) -> Publisher<'s> {
        Publisher {
            store,
            routing,
            login,
            origin,
            refused: None,
            told: None,
        }
    }

    /// The publishers' lock, taken without waiting; none while another publisher holds it, which then owns the
    /// backlog.
    pub fn lock(&self) -> Result<Option<Held>, PublishError> {
        Held::of(self.store)
    }

    /// The folder holding the branch's ref, which changes at each commit and at a hand merge.
    pub fn ref_folder(&self) -> Result<PathBuf, PublishError> {
        Ok(self.store.common_dir()?.join("refs").join("heads"))
    }

    /// Lets `held` go, and takes the lock again when a write landed meanwhile: that write's own publisher found the
    /// lock held and left its commits to this one. None when nothing waits, or another publisher took the lock.
    pub fn release(&self, held: Held) -> Result<Option<Held>, PublishError> {
        drop(held);
        if self.store.unpublished()?.is_none() {
            return Ok(None);
        }
        self.lock()
    }

    /// Pushes until origin's branch has every commit, each task's `status.md` left before the push that brings its events,
    /// [`TOGETHER`] after the push before at the earliest: a failed push is
    /// tried again at [`RETRY`] or at the branch's next change, a refused one once a hand merge moved the branch, and
    /// `tell` hears of each stall once. It returns at once while another publisher holds the lock.
    pub fn run(
        &mut self,
        pause: &mut dyn Pause,
        tell: &mut dyn FnMut(Stall),
    ) -> Result<(), PublishError> {
        let mut held = self.lock()?;
        while let Some(lock) = held {
            loop {
                self.gather(pause)?;
                match self.turn(&lock)? {
                    Push::Clean => break,
                    Push::Pushed => {}
                    Push::Refused { first } => {
                        if first {
                            tell(Stall::Refused);
                        }
                        self.pause(pause, None)?;
                    }
                    Push::Failed { said, waiting } => {
                        tracing::warn!(%said, commits = waiting.count, since = %waiting.since, "co-store: tasks not published");
                        if waiting.age(Timestamp::now()) > LATE
                            && self.told != Some(waiting.since)
                        {
                            tell(Stall::Failing);
                            self.told = Some(waiting.since);
                        }
                        self.pause(pause, Some(Instant::now() + RETRY))?;
                    }
                }
            }
            held = self.release(lock)?;
        }
        Ok(())
    }

    /// Waits until the store's branch moved, or until `until` when one is given: a change to another branch's ref in
    /// the same folder wakes `pause` and waits on.
    fn pause(
        &self,
        pause: &mut dyn Pause,
        until: Option<Instant>,
    ) -> Result<(), PublishError> {
        let before = self.branch()?;
        loop {
            let woke = pause.until_change(until).map_err(PublishError::Paused)?;
            if woke == Woke::Due || self.branch()? != before {
                return Ok(());
            }
        }
    }

    /// Waits until [`TOGETHER`] has passed since the last push, where something waits for the next: what is written
    /// meanwhile goes with it.
    fn gather(&self, pause: &mut dyn Pause) -> Result<(), PublishError> {
        let Some(left) = self.pushes()?.left(SystemTime::now()) else {
            return Ok(());
        };
        if self.store.unpublished()?.is_none() {
            return Ok(());
        }
        let until = Instant::now() + left;
        while pause
            .until_change(Some(until))
            .map_err(PublishError::Paused)?
            == Woke::Changed
        {}
        Ok(())
    }

    fn pushes_file(&self) -> Result<PathBuf, PublishError> {
        Ok(self.store.git_folder()?.join(PUSHES))
    }

    /// The pushes so far; none where no file tells of them.
    fn pushes(&self) -> Result<Pushes, PublishError> {
        let path = self.pushes_file()?;
        let read = || -> io::Result<Option<Pushes>> {
            let Some(text) = fs::read_to_string(&path).if_there()? else {
                return Ok(None);
            };
            Ok(Some(Pushes {
                last: Some(fs::metadata(&path)?.modified()?),
                count: text.trim().parse().unwrap_or_default(),
            }))
        };
        let pushes = read().map_err(|source| PublishError::Pushes {
            path: path.clone(),
            source,
        })?;
        Ok(pushes.unwrap_or_default())
    }

    /// The store's branch, by its commit.
    fn branch(&self) -> Result<String, PublishError> {
        let head = self.git(&["rev-parse", HEADS])?.checked()?.stdout;
        Ok(String::from_utf8_lossy(&head).trim().to_owned())
    }

    /// One push of the next part of what origin's branch lacks, under the publishers' lock `_held`: no event goes out
    /// before the `status.md` that tells of it.
    pub fn turn(&mut self, _held: &Held) -> Result<Push, PublishError> {
        let Some(waiting) = self.store.unpublished()? else {
            self.refused = None;
            self.told = None;
            return Ok(Push::Clean);
        };
        if let Some(seen) = &self.refused {
            let merged = self.merged()?;
            if merged.is_empty() || merged == *seen {
                return Ok(Push::Refused { first: false });
            }
            self.refused = None;
        }
        // `origin` as written, before any `insteadOf`, and no setting that would send the settings' address elsewhere:
        // the push lands where the settings say.
        let named = self
            .git(&["config", "--get", "remote.origin.url"])?
            .checked()?
            .stdout;
        let address = self
            .origin
            .checked(&String::from_utf8_lossy(&named))?
            .to_owned();
        let rewrites = self.git(&["config", "-z", "--get-regexp", REWRITES])?;
        self.origin
            .unrewritten(&String::from_utf8_lossy(&rewrites.stdout))?;
        let left = match self.store.leave_statuses(self.routing) {
            Ok(left) => left,
            // An event that went out without its `status.md` would leave it old until the task's next event.
            Err(error) => {
                let said = format!("no status.md is left: {error}");
                return Ok(Push::Failed { said, waiting });
            }
        };
        // One commit for the push and for origin's branch after it: a write that lands meanwhile stays unpublished.
        let part = self.next(&waiting)?;
        let whole = part == HEADS;
        let next = if whole { left } else { part };
        let next = self
            .git(&["rev-parse", "--verify", &format!("{next}^{{commit}}")])?
            .checked()?
            .stdout;
        let next = String::from_utf8_lossy(&next).trim().to_owned();
        let pushed =
            self.git(&["push", "--porcelain", &address, &format!("{next}:{HEADS}")])?;
        if pushed.succeeded() {
            // A push by address moves no remote branch: origin's is set to what it now holds.
            self.git(&["update-ref", SEEN, &next])?.checked()?;
            // A part of a long backlog is no push of its own: the next part follows at once.
            if whole {
                self.pushed()?;
            }
            return Ok(Push::Pushed);
        }
        let stdout = String::from_utf8_lossy(&pushed.stdout);
        if stdout
            .lines()
            .any(|line| line.starts_with('!') && line.contains(REJECTED))
        {
            tracing::warn!(
                said = %Publisher::said(&pushed),
                commits = waiting.count,
                since = %waiting.since,
                "co-store: origin's tasks branch has commits this store does not",
            );
            self.refused = Some(self.merged()?);
            return Ok(Push::Refused { first: true });
        }
        Ok(Push::Failed {
            said: Publisher::said(&pushed),
            waiting,
        })
    }

    /// Counts a push, and does the upkeep that is due with it.
    fn pushed(&self) -> Result<(), PublishError> {
        let count = self.pushes()?.count;
        if count.is_multiple_of(UPKEEP_EACH) {
            for upkeep in UPKEEP {
                let done = self.git(upkeep)?;
                if !done.succeeded() {
                    tracing::warn!(git = %upkeep.join(" "), said = %Publisher::said(&done), "co-store: the upkeep after a push failed");
                }
            }
        }
        let path = self.pushes_file()?;
        let text = format!("{}\n", count.wrapping_add(1));
        fs::write(&path, text).map_err(|source| PublishError::Pushes { path, source })
    }

    /// The newest commit of the next push: the branch, or the [`AT_ONCE`]th commit origin lacks when more wait. A
    /// part that leaves out a merge's other side is no fast-forward, so a merge goes whole.
    fn next(&self, waiting: &Unpublished) -> Result<String, PublishError> {
        if waiting.count <= AT_ONCE {
            return Ok(HEADS.to_owned());
        }
        let mut args = vec!["rev-list", "--reverse", "--topo-order"];
        args.extend(UNSEEN);
        let listed = self.git(&args)?.checked()?.stdout;
        let listed = String::from_utf8_lossy(&listed);
        let Some(part) = listed.split_whitespace().nth(AT_ONCE - 1) else {
            return Ok(HEADS.to_owned());
        };
        Ok(match self.holds(part, SEEN)? {
            Holds::No => HEADS.to_owned(),
            // Before the first push origin's branch is not here, and a part goes as after it.
            Holds::Yes | Holds::NotHere => part.to_owned(),
        })
    }

    /// Origin's branch as this clone last saw it, when the store has all of it; else empty.
    fn merged(&self) -> Result<String, PublishError> {
        if self.holds(HEADS, SEEN)? != Holds::Yes {
            return Ok(String::new());
        }
        let seen = self.git(&["rev-parse", SEEN])?.checked()?.stdout;
        Ok(String::from_utf8_lossy(&seen).trim().to_owned())
    }

    /// git in the store as the App, however it ended.
    fn git(&self, args: &[&str]) -> Result<Done, RunError> {
        self.store.git_as(self.login.env(), args)
    }

    /// What a git that failed said, on one line of at most [`SAID`] characters.
    fn said(done: &Done) -> String {
        let said = if done.stderr.is_empty() {
            &done.stdout
        } else {
            &done.stderr
        };
        let said = String::from_utf8_lossy(said);
        said.one_line().chars().take(SAID).collect()
    }
}

impl Ancestry for Publisher<'_> {
    fn ran(&self, args: &[&str]) -> Result<Done, RunError> {
        self.git(args)
    }
}

/// The logs of a store's publishers. The daemon keeps its own, in its own folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Logs {
    /// Of those that the daemon started.
    pub daemon: PathBuf,
    /// Of those that members' commands started.
    pub commands: PathBuf,
}

impl Logs {
    /// Those of the store `id` under `home`.
    pub fn of(home: &Home, id: &StoreId) -> Logs {
        Logs {
            daemon: home.state_dir(id).join(LOG),
            commands: home.members_dir(id).join(LOG),
        }
    }
}

/// Where to look for why a push failed.
impl fmt::Display for Logs {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} or {}",
            self.daemon.display(),
            self.commands.display()
        )
    }
}

/// Starts `<program> publish` after a write, detached: in a session of its own, its standard input empty and its
/// output appended to a log, so the writer's caller never waits on it.
#[derive(Clone, Debug)]
pub struct Spawn {
    program: PathBuf,
    log: PathBuf,
}

impl Spawn {
    /// Starts `program publish`, its output appended to `log`.
    pub fn new(program: PathBuf, log: PathBuf) -> Spawn {
        Spawn { program, log }
    }

    /// Starts the publisher; a start that fails is a warning, never the writer's error. A thread reaps the child, so
    /// a long-lived writer, the daemon, keeps no exited one.
    pub fn start(&self) {
        let child = match self.spawn() {
            Ok(child) => child,
            Err(e) => {
                tracing::warn!(program = %self.program.display(), log = %self.log.display(), error = %e, "co-store: the publisher did not start");
                return;
            }
        };
        let reaped = thread::Builder::new()
            .name("co-publish-reap".to_owned())
            .spawn(move || Spawn::reap(child));
        if let Err(e) = reaped {
            tracing::warn!(error = %e, "co-store: no thread reaps the publisher");
        }
    }

    fn spawn(&self) -> io::Result<Child> {
        if let Some(folder) = self.log.parent() {
            fs::create_dir_all(folder)?;
        }
        let log = OpenOptions::new()
            .append(true)
            .create(true)
            .open(&self.log)?;
        Command::new(&self.program)
            .arg(COMMAND)
            .stdin(Stdio::null())
            .stdout(log.try_clone()?)
            .stderr(log)
            .new_session()
            .spawn()
    }

    fn reap(mut child: Child) {
        if let Err(e) = child.wait() {
            tracing::debug!(error = %e, "co-store: the publisher was not reaped");
        }
    }
}
