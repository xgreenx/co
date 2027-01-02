//! The processes as the kernel records them, those above this one and every one running, and the real gh and git
//! behind the company's shims.
//!
//! A command can set any environment variable it likes for itself and its children, but not for the processes that
//! started it. So the session running a command is read from the Claude Code process above it, and the programs co
//! runs itself are found on a PATH without the shims.

mod alone;
#[cfg(target_os = "macos")]
mod darwin;
mod git_version;
mod group;
mod launcher;
mod lead;
#[cfg(target_os = "linux")]
mod linux;
mod noted;
mod others;
mod own;
mod run;
mod said;
mod sessions;
mod start;
mod steady;

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    env,
    ffi::{
        OsStr,
        OsString,
    },
    fmt,
    fs,
    io::{
        self,
        Read,
    },
    os::unix::fs::PermissionsExt,
    path::{
        Path,
        PathBuf,
    },
    sync::LazyLock,
};

use regex::Regex;
use serde::{
    Deserialize,
    Deserializer,
    Serialize,
};

use crate::{
    lenient::Lenient,
    pattern,
};

pub use alone::StartsAlone;
pub use git_version::{
    GitVersion,
    NoGitVersion,
};
pub use group::LeadsGroup;
pub use launcher::{
    CliTokens,
    LauncherRecord,
    LauncherRoots,
    LimitWindow,
    PlanLimit,
    SharedRecord,
};
pub use lead::StartLead;
pub use noted::NotedPrograms;
pub use others::{
    OthersClone,
    SANDBOX,
    UNSTARTED,
};
pub use own::{
    HoldError,
    Own,
    Owned,
};
pub use run::{
    Command,
    CommandRunner,
    Done,
    Exited,
    RunError,
    System,
};
pub use said::Say;
pub use sessions::{
    Attendance,
    Presence,
    Sessions,
    SessionsError,
    Wakes,
};
pub use start::ProcessStart;
pub use steady::SteadyGit;

use jiff::tz::TimeZone;

/// The variable claude sets in every process it starts, so a claude started inside another one carries it.
pub const CLAUDE_CHILD: &str = "CLAUDECODE";

/// The executable of Claude Code as installed: the desktop app's, the native build, or `claude`.
static CLAUDE_EXE: LazyLock<Regex> =
    pattern!(r"/\.claude/remote/ccd-cli/[^/]+$|/claude/versions/[^/]+$|/claude$");

/// The variable the desktop app starts a claude with: the member its session is.
pub const HOST_SESSION: &str = "CLAUDE_CODE_HOST_SESSION_ID";

/// The first bytes of bin/shims/gh and bin/shims/git carry this marker, so a PATH entry holding them is skipped.
const SHIM_MARKER: &[u8] = b"co shim";

/// The folder of the system's own programs. Its `git` on macOS is a stub, which looks up the developer tools' git at
/// each start and takes twice git's own start over it.
const SYSTEM_BIN: &str = "/usr/bin";

/// Where `xcode-select -s` links the developer folder it is told to use.
const SELECTED: &str = "/var/db/xcode_select_link";

/// The developer folder macOS uses while none is selected.
const XCODE: &str = "/Applications/Xcode.app/Contents/Developer";

/// What git calls a repository's own: the variables that point git at another repository, index, object store or
/// ref namespace than the folder's. Git sets them for a hook and for all a hook starts.
const REPOSITORY: [&str; 15] = [
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_COMMON_DIR",
    "GIT_CONFIG",
    "GIT_CONFIG_PARAMETERS",
    "GIT_DIR",
    "GIT_GRAFT_FILE",
    "GIT_IMPLICIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_NAMESPACE",
    "GIT_NO_REPLACE_OBJECTS",
    "GIT_OBJECT_DIRECTORY",
    "GIT_PREFIX",
    "GIT_REPLACE_REF_BASE",
    "GIT_SHALLOW_FILE",
    "GIT_WORK_TREE",
];

/// A process id.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub struct Pid(pub i32);

/// A process as this user may read it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Proc {
    /// Its id.
    pub pid: Pid,
    /// Its parent's id.
    pub ppid: Pid,
    /// The executable the kernel names; empty where it hides it.
    pub exe: String,
    /// Its arguments.
    pub argv: Vec<String>,
    /// The environment it started with; none where the kernel hides it (macOS platform binaries such as /bin/zsh).
    pub env: Option<BTreeMap<String, String>>,
    /// When it started, in seconds since the epoch.
    pub since: i64,
}

impl Pid {
    /// This process.
    pub fn own() -> Pid {
        Pid(std::process::id() as i32)
    }

    /// This process and the ones above it, nearest first, up to but not including launchd or init.
    pub fn ancestors(self) -> Vec<Proc> {
        self.ancestors_by(Pid::read)
    }

    /// This process and the ones above it as `read` gives each, nearest first, up to but not including launchd or
    /// init. The chain ends below a parent that started after its child: the parent exited and the system gave its
    /// pid to another process. Start times count in seconds, so a pid reused within its child's start second passes.
    pub fn ancestors_by(self, read: impl Fn(Pid) -> Option<Proc>) -> Vec<Proc> {
        let mut chain: Vec<Proc> = Vec::new();
        let mut pid = self;
        while pid.0 > 1 && chain.len() < 64 {
            let Some(proc) = read(pid) else { break };
            if chain.last().is_some_and(|child| proc.since > child.since) {
                break;
            }
            pid = proc.ppid;
            chain.push(proc);
        }
        chain
    }
}

impl Proc {
    /// Its pid with when it started.
    pub fn start(&self) -> ProcessStart {
        ProcessStart {
            pid: self.pid,
            started: lstart(self.since),
        }
    }

    /// The value of `--name=value` or `--name value` in its arguments.
    pub fn flag(&self, name: &str) -> Option<&str> {
        self.argv
            .iter()
            .enumerate()
            .find_map(|(i, a)| match a.strip_prefix(name) {
                Some(rest) if rest.starts_with('=') => Some(&rest[1..]),
                Some("") => self.argv.get(i + 1).map(String::as_str),
                _ => None,
            })
    }

    /// Whether the executable the kernel names is Claude Code as installed, or node running the npm package.
    pub fn is_claude(&self) -> bool {
        CLAUDE_EXE.is_match(&self.exe)
            || Path::new(&self.exe)
                .file_name()
                .is_some_and(|n| n == "node")
                && self
                    .argv
                    .get(1)
                    .is_some_and(|a| a.ends_with("@anthropic-ai/claude-code/cli.js"))
    }

    /// Whether another claude started the claude next above in `chain`, a process and its ancestors: one stands above it,
    /// or it started with [`CLAUDE_CHILD`], which it keeps when the shell between them is gone. None where its
    /// environment does not read, which tells neither.
    pub fn nested(chain: &[Proc]) -> Option<bool> {
        let mut claudes = chain.iter().filter(|proc| proc.is_claude());
        let Some(own) = claudes.next() else {
            return Some(false);
        };
        if claudes.next().is_some() {
            return Some(true);
        }
        own.env.as_ref().map(|env| env.contains_key(CLAUDE_CHILD))
    }
}

/// Claude Code's record of a running claude, `~/.claude/sessions/<pid>.json`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionRecord {
    /// The process it records.
    pub pid: Option<i32>,
    /// When that process started, as `ps -o lstart` prints it.
    pub proc_start: Option<String>,
    /// The Claude conversation it runs.
    pub session_id: Option<String>,
    /// The app's id of the member it runs for.
    pub host_session_id: Option<String>,
    /// The folder that it was started in. None where claude writes it in a shape co does not read, so a change of it hides
    /// no session.
    #[serde(default, deserialize_with = "Lenient::option")]
    pub cwd: Option<String>,
    /// When claude last wrote it, in milliseconds since 1970.
    pub updated_at: Option<i64>,
    /// `busy` while its claude runs a turn, `waiting` while a question in its window holds the turn up.
    pub status: Option<String>,
    /// When `status` last changed, in milliseconds since 1970. None where claude writes it in a shape co does not
    /// read, so a change of it hides no session.
    #[serde(default, deserialize_with = "Lenient::option")]
    pub status_updated_at: Option<i64>,
    /// The names a person gave its session and changed later; a `/clear` alone adds none. None where claude writes them
    /// in a shape co does not read, so a change of theirs hides no session.
    #[serde(
        default,
        deserialize_with = "FormerName::known",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub former_names: Vec<FormerName>,
}

impl SessionRecord {
    /// The record in the file `path`, or none. Claude writes a shorter record over a longer one and cuts the rest off
    /// afterwards, so a running claude's record can have the end of its former one behind it.
    fn read(path: &Path) -> Option<SessionRecord> {
        let raw = fs::read(path).ok()?;
        SessionRecord::deserialize(&mut serde_json::Deserializer::from_slice(&raw)).ok()
    }
}

/// A name a session had, with the conversation it was given in: the one the session runs, or one before a `/clear`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FormerName {
    /// That conversation's id.
    pub session_id: Option<String>,
}

impl FormerName {
    /// The names a record lists, none for a list of another shape.
    fn known<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Vec<FormerName>, D::Error> {
        Lenient::deserialize(deserializer)
            .map(|names| names.into_option().unwrap_or_default())
    }
}

/// The records Claude Code keeps of its running claudes, one `<pid>.json` each in one folder.
#[derive(Clone, Debug)]
pub struct SessionRecords(pub PathBuf);

impl SessionRecords {
    /// The record of `pid`, or none.
    pub fn record(&self, pid: Pid) -> Option<SessionRecord> {
        SessionRecord::read(&self.0.join(format!("{}.json", pid.0)))
    }

    /// The Claude conversations the records of `member`'s processes name ([`SessionRecord::conversations`]).
    pub fn conversations_of(
        &self,
        member: &str,
    ) -> Result<BTreeSet<String>, SessionsError> {
        let records = self.all()?.0;
        let mine = records.iter().filter(|record| record.runs_for(member));
        Ok(mine
            .flat_map(SessionRecord::conversations)
            .map(str::to_owned)
            .collect())
    }

    /// The outermost process in `chain` that runs the claude program and whose own record names its pid and the
    /// start time the kernel gives, with that record.
    fn outermost<'a>(&self, chain: &'a [Proc]) -> Option<(&'a Proc, SessionRecord)> {
        chain.iter().rev().find_map(|p| {
            let record = self.record(p.pid)?;
            let own = p.is_claude()
                && record.pid == Some(p.pid.0)
                && record.started_at(p.since);
            own.then_some((p, record))
        })
    }

    /// The member id and Claude session id of the outermost Claude Code process in `chain`.
    ///
    /// A process is claude only when it runs the claude program and its own record names its pid and the start time
    /// the kernel gives, so a command that outlives its shell names no session. The ids come from what the kernel
    /// holds: the host id from the environment the desktop app started it with, the Claude session id from its
    /// `--session-id`. Only a headless claude, which has neither, is named by its record, a file the user can write.
    pub fn claude_session(&self, chain: &[Proc]) -> Option<(String, Option<String>)> {
        let (p, record) = self.outermost(chain)?;
        let claude = p.flag("--session-id").map(str::to_owned);
        let given = |id: &String| !id.is_empty();
        if let Some(host) = p
            .env
            .as_ref()
            .and_then(|env| env.get(HOST_SESSION))
            .filter(|h| !h.is_empty())
        {
            return Some((host.clone(), claude));
        }
        // An empty id names nothing: the next one does.
        let headless = claude.filter(given).or(record.session_id.filter(given))?;
        Some((headless.clone(), Some(headless)))
    }

    /// The conversation of the outermost claude in `chain`: its flag's, else its record's. A `/clear` changes only the
    /// record, a file the user can write: it then counts where `began`, the staff log's last, names the same one.
    pub fn conversation(&self, chain: &[Proc], began: Option<&str>) -> Option<String> {
        let (p, record) = self.outermost(chain)?;
        let given = |a: &&str| !a.is_empty();
        let argv = p
            .flag("--resume")
            .filter(given)
            .or_else(|| p.flag("--session-id").filter(given));
        let recorded = record.session_id.filter(|r| !r.is_empty());
        match (argv, recorded) {
            (Some(a), Some(r)) if a != r => {
                began.is_some_and(|began| began == r).then_some(r)
            }
            (Some(a), _) => Some(a.to_owned()),
            (None, r) => r,
        }
    }
}

/// The variables whose token gh uses in place of its stored login.
const GH_TOKENS: [&str; 2] = ["GH_TOKEN", "GITHUB_TOKEN"];

/// An environment for a child process, its names and values as the OS holds them.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Env(pub BTreeMap<OsString, OsString>);

impl fmt::Debug for Env {
    /// The names alone: a value can be a credential.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_set().entries(self.0.keys()).finish()
    }
}

impl Env {
    /// The folders of the system's own programs, as a PATH.
    pub const SYSTEM_PATH: &str = "/usr/bin:/bin";

    /// This process's environment, a variable that is not UTF-8 included.
    pub fn current() -> Env {
        Env(env::vars_os().collect())
    }

    /// The environment of a program that gets nothing of this process's own, as one that is given a secret: the system's
    /// programs on its PATH, and a home that holds no settings.
    pub fn system() -> Env {
        Env::default().with([("PATH", Env::SYSTEM_PATH), ("HOME", "/var/empty")])
    }

    /// This environment with each variable of `set` at its value there.
    pub fn with<const N: usize>(mut self, set: [(&str, &str); N]) -> Env {
        self.0
            .extend(set.map(|(name, value)| (name.into(), value.into())));
        self
    }

    /// The environment for the gh and git co runs itself: [`Env::real_with`] the developer tools this machine uses.
    pub fn real(self) -> Env {
        self.real_with(&Env::developer_folder().join("usr/bin"))
    }

    /// The folder of Apple's developer tools that this machine uses, there or not.
    pub fn developer_folder() -> PathBuf {
        fs::read_link(SELECTED).unwrap_or_else(|_| PathBuf::from(XCODE))
    }

    /// PATH without the folders that hold a company shim, which would judge co's own calls again; and `tools`,
    /// where it holds a git, once and right before `/usr/bin`, so git starts without the system's stub.
    pub fn real_with(mut self, tools: &Path) -> Env {
        let path = self.0.get(OsStr::new("PATH")).cloned();
        let path = path.unwrap_or_else(|| OsString::from("/bin:/usr/bin"));
        let shims = ["gh", "git", "cargo", "forge", "docker"];
        let mut dirs: Vec<PathBuf> = env::split_paths(&path)
            .filter(|d| !shims.iter().any(|t| d.join(t).is_shim()))
            .collect();
        let system = dirs.iter().position(|d| d == Path::new(SYSTEM_BIN));
        if let Some(system) = system
            && !dirs.iter().any(|d| d == tools)
            && tools.join("git").is_file()
        {
            dirs.insert(system, tools.to_owned());
        }
        let mut kept = OsString::new();
        for (n, dir) in dirs.into_iter().enumerate() {
            if n > 0 {
                kept.push(":");
            }
            kept.push(dir);
        }
        self.0.insert(OsString::from("PATH"), kept);
        self
    }

    /// The environment for a git whose repository is the folder co names, whatever the caller's names.
    pub fn for_repo(mut self) -> Env {
        self.0
            .retain(|name, _| !REPOSITORY.iter().any(|r| name == r));
        self
    }

    /// The environment for a git that reads the settings of the repository it runs in alone, none of the user's or the
    /// system's, and that asks nobody for a password.
    pub fn own_git(mut self) -> Env {
        let kept = |name: &OsStr| {
            !name.to_str().is_some_and(|name| name.starts_with("GIT_"))
                && name != "SSH_ASKPASS"
        };
        self.0.retain(|name, _| kept(name));
        self.with([
            ("GIT_CONFIG_GLOBAL", "/dev/null"),
            ("GIT_CONFIG_NOSYSTEM", "1"),
            ("GIT_TERMINAL_PROMPT", "0"),
        ])
    }

    /// The environment for a gh that acts as its own stored login: without the tokens gh takes over it.
    pub fn without_tokens(mut self) -> Env {
        self.0
            .retain(|name, _| !GH_TOKENS.iter().any(|token| name == token));
        self
    }

    /// The environment for a gh that acts with `token` in place of its own stored login.
    pub fn with_token(self, token: &str) -> Env {
        let mut env = self.without_tokens();
        env.0
            .insert(OsString::from("GH_TOKEN"), OsString::from(token));
        env
    }

    /// The first `tool` on this PATH that is not a company shim, a relative entry read from `cwd`.
    pub fn which_real(&self, tool: &str, cwd: &Path) -> Option<PathBuf> {
        self.on_path(tool, cwd)
            .find(|candidate| !candidate.is_shim())
    }

    /// Each program `tool` on this PATH in its order, a relative entry read from `cwd`.
    pub(crate) fn on_path(
        &self,
        tool: &str,
        cwd: &Path,
    ) -> impl Iterator<Item = PathBuf> {
        let folders = self
            .0
            .get(OsStr::new("PATH"))
            .into_iter()
            .flat_map(env::split_paths);
        let candidates = folders.map(move |d| {
            cwd.join(if d.as_os_str().is_empty() {
                Path::new(".")
            } else {
                &d
            })
            .join(tool)
        });
        candidates.filter(|candidate| {
            fs::metadata(candidate)
                .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        })
    }

    /// The program `tool` that [`Env::which_real`] finds from `cwd` on the PATH of [`Env::real`]; its bare name where
    /// that has none.
    pub fn real_tool(&self, tool: &str, cwd: &Path) -> PathBuf {
        let real = self.clone().real();
        real.which_real(tool, cwd)
            .unwrap_or_else(|| PathBuf::from(tool))
    }
}

/// A program's file.
pub trait Program {
    /// Its first bytes, 256 at most.
    fn head(&self) -> io::Result<Vec<u8>>;

    /// Whether it is a company shim; one this user cannot read is none.
    fn is_shim(&self) -> bool {
        let head = self.head().unwrap_or_default();
        head.windows(SHIM_MARKER.len())
            .any(|bytes| bytes == SHIM_MARKER)
    }
}

impl Program for Path {
    fn head(&self) -> io::Result<Vec<u8>> {
        let mut head = Vec::new();
        fs::File::open(self)?.take(256).read_to_end(&mut head)?;
        Ok(head)
    }
}

/// A start as `ps -o lstart` prints it and claude records it, in this machine's time zone.
fn lstart(since: i64) -> String {
    match jiff::Timestamp::from_second(since) {
        Ok(at) => at
            .to_zoned(TimeZone::system())
            .strftime("%a %b %e %H:%M:%S %Y")
            .to_string(),
        Err(_) => String::new(),
    }
}
