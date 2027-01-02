//! A member's wake: its claude continues the member's conversation headless, in a session of its own, with the few
//! variables it needs from the watcher's environment and the settings of a wake, until it has read its inbox and
//! answered.

use std::{
    collections::BTreeMap,
    ffi::{
        OsStr,
        OsString,
    },
    fs::{
        self,
        File,
        OpenOptions,
    },
    io::{
        self,
        Read,
        Seek,
    },
    iter,
    os::unix::process::ExitStatusExt,
    path::{
        Path,
        PathBuf,
    },
    process::{
        Child,
        Command,
        Stdio,
    },
    time::Duration,
};

use co_core::{
    Build,
    CLAUDE_CHILD,
    Compaction,
    Env,
    Exited,
    HOST_SESSION,
    Home,
    LeadsGroup as _,
    MANAGER,
    StartsAlone as _,
};
use co_session::{
    session::SessionId,
    summon::Summon,
    transcript::Transcript,
};
use co_store::{
    exchanges::Exchanges,
    roster::{
        Directory,
        DirectoryError,
    },
    store::ReadStore,
};
use co_sys::{
    NewSession,
    OwnFolder as _,
};
use co_usage::SignedIn as _;
use serde::{
    Deserialize,
    de::IgnoredAny,
};
use thiserror::Error;

use crate::{
    profile::Profile,
    servers::WakeServers,
    sources::Sources,
};

/// The variables a woken claude keeps from the watcher's environment, which launchd gives it: where it runs, who for,
/// and its locale. Nothing else passes, so no token or API key of the watcher's reaches a woken session, which signs in
/// as the user.
pub const KEPT: [&str; 9] = [
    "HOME", "PATH", "USER", "LOGNAME", "SHELL", "TMPDIR", "LANG", "LC_ALL", "LC_CTYPE",
];

/// What a member's own session reads first while a watcher's wake of it runs.
pub const BESIDE: &str = "A headless wake of this session runs now, in your clones and under your name. Until co-watch's \
notice that it has ended, touch no clone, push nothing and run no `co` command that writes; answer whoever prompts you \
from what you can read. `co staff card --hook` repeats this paragraph while the wake runs.\n\n";

/// The variable that marks a claude the watcher woke.
pub const WAKE: &str = "CO_WATCHER_WAKE";

/// The whole environment of one member's wake.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WakeEnv {
    vars: Vec<(OsString, OsString)>,
}

impl WakeEnv {
    /// The environment of `member`'s wake, keeping [`KEPT`] of `parent`, the watcher's own: what a claude that signs in starts with, its member id,
    /// `CO_WATCHER_WAKE`, which keeps a mod that delivers from listening in a run whose prompt already
    /// names the messages, and the `window` it compacts itself in, if any.
    pub fn of(
        member: &str,
        window: Option<u64>,
        parent: impl IntoIterator<Item = (OsString, OsString)>,
    ) -> WakeEnv {
        let kept = parent
            .into_iter()
            .filter(|(name, _)| KEPT.iter().any(|kept| OsStr::new(kept) == name));
        let mut vars: Vec<(OsString, OsString)> =
            Env(kept.collect()).signed_in().0.into_iter().collect();
        vars.extend([
            (HOST_SESSION.into(), member.into()),
            (WAKE.into(), "1".into()),
        ]);
        vars.extend(
            window.map(|window| (Compaction::VARIABLE.into(), window.to_string().into())),
        );
        WakeEnv { vars }
    }

    /// The member whose wake `env`, a process's starting environment, is; none for any other. A claude a wake
    /// started inherits it with claude's own marker, and is no wake.
    pub fn woken(env: &BTreeMap<String, String>) -> Option<&str> {
        let wake = env.get(WAKE).is_some_and(|wake| wake == "1")
            && !env.contains_key(CLAUDE_CHILD);
        env.get(HOST_SESSION).filter(|_| wake).map(String::as_str)
    }

    /// Gives `command` this environment and no other.
    pub fn apply(&self, command: &mut Command) {
        command
            .env_clear()
            .envs(self.vars.iter().map(|(name, value)| (name, value)));
    }
}

/// The flags that summarize a wake's thinking: hidden ones, which a claude release may drop, or drop the value of.
pub const THINKING: [&str; 2] = ["--thinking-display", "summarized"];

/// A wake to run: the member, the conversation it continues if any, where it runs and the messages it is summoned for.
#[derive(Clone, Copy, Debug)]
pub struct Woken<'w> {
    /// The member's id.
    pub member: &'w str,
    /// The claude conversation it continues, or the member's last one when it begins an `empty` one.
    pub claude: &'w str,
    /// Whether it begins an empty conversation: under the name of `claude` where none lies there, which is the one that the
    /// member's chat opens in the app.
    pub empty: bool,
    /// The folder it runs in.
    pub cwd: &'w Path,
    /// The unread messages it is summoned for, by id.
    pub unread: &'w [String],
}

/// A wake that answered nothing.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum WakeError {
    /// Its claude ended without a result: something stopped it, as a restart of the Mac does.
    #[error("claude printed no result")]
    Cut,
    /// It failed, as the text says.
    #[error("{0}")]
    Failed(String),
}

/// How the watcher wakes members: the `co` command their prompt names, the model, the folder each wake prints its
/// result into, the home whose claude it starts, the watcher's own environment and how long a wake may run.
#[derive(Clone, Debug)]
pub struct Resume {
    /// The `co` command the prompt names.
    pub co: String,
    /// The model the wake runs on.
    pub model: String,
    /// Where each wake prints `<member>.json` and `<member>.err`.
    pub folder: PathBuf,
    /// The home whose claude and session profile the wake starts with.
    pub home: Home,
    /// The build whose `roles.toml` sets the effort of each role, and whose `wake.toml` the tool servers of each wake.
    pub build: Build,
    /// The settings file each wake is given beside the user's own; without one a wake starts with the user's alone,
    /// and while it does not exist none starts.
    pub settings: Option<PathBuf>,
    /// The watcher's environment, of which a wake keeps [`KEPT`].
    pub env: Vec<(OsString, OsString)>,
    /// How long a wake runs before it is stopped.
    pub deadline: Duration,
}

impl Resume {
    /// The settings a wake of any session reads: the user's and those of [`Resume::settings`], none of the folder it
    /// starts in, whose copy may be older. A file that is not there fails the wake: it holds the hooks and the refused
    /// commands, and a session without them runs unguarded.
    fn sources(&self) -> Result<Vec<OsString>, WakeError> {
        match &self.settings {
            Some(settings) => Sources(settings.clone())
                .flags()
                .map_err(|gone| WakeError::Failed(gone.to_string())),
            None => Ok(Sources::of_user()),
        }
    }

    /// The flags of the wake of the member whose session is `session`, as `store`'s staff has it, with the tool servers that the
    /// build names now; none for a session the staff does not hold.
    fn flags(
        &self,
        store: &ReadStore,
        session: &str,
    ) -> Result<Vec<OsString>, WakeError> {
        let unread = |why: &dyn std::fmt::Display| {
            WakeError::Failed(format!(
                "the session profile of {session} did not read: {why}"
            ))
        };
        let roster = store.roster().map_err(|error| unread(&error))?;
        let Some(member) = roster.by_session(session) else {
            return Ok(Vec::new());
        };
        let servers = WakeServers::of(&self.build).map_err(|error| unread(&error))?;
        Ok(Profile::of(member, &self.build).argv(&self.home, &servers))
    }

    /// Whether no conversation lies under the name `claude`.
    fn is_free(&self, claude: &str) -> bool {
        let Ok(id) = claude.parse::<SessionId>() else {
            return false;
        };
        let lies = Transcript::of_session(&self.home.claude_projects(), &id);
        lies.inspect_err(|error| {
            tracing::warn!(%error, claude, "co_staff::wake::Resume::launch: whether a conversation lies there did not read; the wake begins under a new name");
        })
        .is_ok_and(|lies| lies.is_none())
    }

    /// Runs `wake` to its end and gives the conversation it ran in, which the next wake resumes. Its claude
    /// starts with the member's session profile, as `store`'s staff has it, and its prompt last; a roster that does not
    /// read fails the wake before any claude starts. `launched` hears the pid right after
    /// the spawn; its error stops the wake. A claude that refuses [`THINKING`] runs again without it.
    pub fn launch(
        &self,
        store: &ReadStore,
        wake: &Woken<'_>,
        launched: &mut dyn FnMut(u32) -> io::Result<()>,
    ) -> Result<Option<String>, WakeError> {
        FileName::of(wake.member).ok_or_else(|| {
            WakeError::Failed(format!(
                "{:?} is no member id a wake prints under",
                wake.member
            ))
        })?;
        let flags = self.flags(store, wake.member)?;
        let ids: Vec<&str> = wake.unread.iter().map(String::as_str).collect();
        let prompt = OsString::from(Summon { ids, co: &self.co }.to_string());
        let goes_on = match wake.empty {
            false => Some("--resume"),
            // Claude refuses a name that is in use.
            true => self.is_free(wake.claude).then_some("--session-id"),
        };
        let goes_on = goes_on.into_iter().flat_map(|flag| [flag, wake.claude]);
        let mut argv: Vec<OsString> = iter::once("-p")
            .chain(goes_on)
            .chain(["--model", &self.model, "--output-format", "json"])
            .map(OsString::from)
            .collect();
        argv.extend(self.sources()?);
        argv.extend(flags);
        let thinking: Vec<OsString> = THINKING
            .iter()
            .map(OsString::from)
            .chain([prompt.clone()])
            .collect();
        let (mut code, mut error) =
            self.run(wake, &[argv.as_slice(), &thinking].concat(), launched)?;
        if code != 0 && error.contains(&format!("option '{}", THINKING[0])) {
            tracing::warn!(
                member = wake.member,
                refused = %THINKING.join(" "),
                "co_staff::wake::Resume::launch: claude refuses an option; waking the member without it"
            );
            (code, error) =
                self.run(wake, &[argv.as_slice(), &[prompt]].concat(), launched)?;
        }
        let printed = Printed::of(&self.folder, wake.member).unwrap_or_default();
        if code != 0 || printed.is_error() {
            let said = printed.result().unwrap_or_else(|| {
                let error = error.trim();
                let skip = error.chars().count().saturating_sub(300);
                error.chars().skip(skip).collect()
            });
            return Err(WakeError::Failed(format!("claude exit {code}: {said}")));
        }
        Ok(printed.session_id())
    }

    /// The conversation a wake whose process is gone continued in, by the result it printed: a wake that printed
    /// none was cut.
    pub fn ended(&self, member: &str) -> Result<Option<String>, WakeError> {
        let printed = Printed::of(&self.folder, member)
            .filter(|printed| !printed.is_empty())
            .ok_or(WakeError::Cut)?;
        if printed.is_error() {
            let said = printed
                .result()
                .unwrap_or_else(|| "an error with no result".to_owned());
            return Err(WakeError::Failed(format!("claude: {said}")));
        }
        Ok(printed.session_id())
    }

    /// The tokens of context the member's last wake's last model call read.
    pub fn context(&self, member: &str) -> Option<u64> {
        Printed::of(&self.folder, member)?.context()
    }

    /// The context at which Claude Code compacts the conversation of the member whose session is `session`, by its role in
    /// `store`, or by the review that it holds; none where the settings name no size. A wake has no chat whose plugin co could
    /// ask for it sooner.
    pub fn compacted_at(&self, store: &ReadStore, session: &str) -> Option<u64> {
        let role = Resume::role(store, session)
            .inspect_err(|error| tracing::warn!(%error, "co_staff::wake::Resume: the member's role did not read"))
            .ok()?;
        self.size(store, session, role.as_deref())
            .inspect_err(|error| tracing::warn!(%error, "co_staff::wake::Resume: no size to compact at was read"))
            .ok()?
            .map(|size| size.by_claude())
    }

    /// When the conversation that the chat of `session` runs, as `store`'s staff has it, is compacted.
    fn size(
        &self,
        store: &ReadStore,
        session: &str,
        role: Option<&str>,
    ) -> Result<Option<Compaction>, WakeError> {
        let unread = |why: &dyn std::fmt::Display| WakeError::Failed(why.to_string());
        let roster = store.roster().map_err(|error| unread(&error))?;
        let size = match roster.running.get(session) {
            Some(running) => {
                let runs = (session, running.conversation.as_str());
                Exchanges::compaction(&self.build, &roster, role, runs)
            }
            None => self.build.compaction(role),
        };
        size.map_err(|error| unread(&error))
    }

    /// The role of the member whose session is `session`: the staff's, else a manager's where an open task names it one.
    fn role(store: &ReadStore, session: &str) -> Result<Option<String>, DirectoryError> {
        if let Some(member) = store.roster()?.by_session(session) {
            return Ok(Some(member.role.clone()));
        }
        let manages = Directory::load(store)?.is_manager(session);
        Ok(manages.then(|| MANAGER.to_owned()))
    }

    /// When the conversations of `role` are compacted; none, too, where the settings do not read, so a member still wakes.
    fn compaction(&self, role: Option<&str>) -> Option<Compaction> {
        self.build
            .compaction(role)
            .inspect_err(|error| tracing::warn!(%error, "co_staff::wake::Resume: no size to compact at was read"))
            .ok()
            .flatten()
    }

    /// Runs claude once with `argv`: its exit code, negative for a signal, and what it printed on standard error.
    fn run(
        &self,
        wake: &Woken<'_>,
        argv: &[OsString],
        launched: &mut dyn FnMut(u32) -> io::Result<()>,
    ) -> Result<(i32, String), WakeError> {
        let cannot = |e: io::Error| WakeError::Failed(format!("cannot run claude: {e}"));
        self.folder.make_own().map_err(cannot)?;
        let out = File::create(self.folder.join(format!("{}.json", wake.member)))
            .map_err(cannot)?;
        let mut err = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(true)
            .open(self.folder.join(format!("{}.err", wake.member)))
            .map_err(cannot)?;
        let mut command = Command::new(self.home.claude());
        command
            .args(argv)
            .current_dir(wake.cwd)
            .stdin(Stdio::null())
            .stdout(out)
            .stderr(err.try_clone().map_err(cannot)?)
            .new_session();
        let window = self.compaction(None).map(|compaction| compaction.window);
        WakeEnv::of(wake.member, window, self.env.iter().cloned()).apply(&mut command);
        let mut claude = Claude(command.start_alone().map_err(cannot)?);
        if let Err(e) = launched(claude.0.id()) {
            claude.stop();
            return Err(cannot(e));
        }
        match Exited::watch(&claude.0).within(self.deadline) {
            Ok(Ok(())) => {}
            Ok(Err(e)) => {
                claude.stop();
                return Err(cannot(e));
            }
            Err(_running) => {
                claude.stop();
                let deadline = self.deadline.as_secs_f64();
                return Err(WakeError::Failed(format!(
                    "claude ran past {deadline:.0} s and was stopped"
                )));
            }
        }
        let status = claude.0.wait().map_err(cannot)?;
        let code = status
            .code()
            .or(status.signal().map(|signal| -signal))
            .unwrap_or(-1);
        let mut said = Vec::new();
        err.rewind()
            .and_then(|()| err.read_to_end(&mut said))
            .map_err(cannot)?;
        Ok((code, String::from_utf8_lossy(&said).into_owned()))
    }
}

/// A wake's running claude.
struct Claude(Child);

impl Claude {
    /// Kills it with the process group it leads, its Bash commands, MCP servers and subagents, and reaps it.
    fn stop(&mut self) {
        // Unreaped, its pid is still its own and its group's id.
        self.0.kill_group();
        drop(self.0.wait());
    }
}

/// A member id that names a file in the wakes folder: not empty, no `/`, and no leading `.`, so it never climbs out
/// or hides.
pub(crate) struct FileName;

impl FileName {
    /// `name`, when it is one.
    pub(crate) fn of(name: &str) -> Option<&str> {
        (!name.is_empty() && !name.starts_with('.') && !name.contains('/'))
            .then_some(name)
    }
}

/// What a wake's claude printed: `<member>.json`, its `--output-format json` result. A key of another type than
/// claude prints reads as absent, so one odd key never hides the rest.
#[derive(Debug, Default, Deserialize)]
struct Printed {
    #[serde(default)]
    is_error: Field<bool>,
    #[serde(default)]
    result: Field<String>,
    #[serde(default)]
    session_id: Field<String>,
    #[serde(default)]
    usage: Field<Usage>,
    #[serde(flatten)]
    other: BTreeMap<String, IgnoredAny>,
}

#[derive(Debug, Deserialize)]
struct Usage {
    #[serde(default)]
    iterations: Field<Vec<Field<Iteration>>>,
}

/// One model call of a wake.
#[derive(Debug, Deserialize)]
struct Iteration {
    #[serde(default)]
    input_tokens: Field<u64>,
    #[serde(default)]
    cache_read_input_tokens: Field<u64>,
    #[serde(default)]
    cache_creation_input_tokens: Field<u64>,
}

/// One key of a printed result: absent, of the type claude prints, or of another.
#[derive(Debug, Default, Deserialize)]
#[serde(untagged)]
enum Field<T> {
    Typed(T),
    Other(IgnoredAny),
    #[default]
    #[serde(skip)]
    Absent,
}

impl<T> Field<T> {
    fn typed(&self) -> Option<&T> {
        match self {
            Field::Typed(value) => Some(value),
            Field::Other(_) | Field::Absent => None,
        }
    }

    fn is_absent(&self) -> bool {
        matches!(self, Field::Absent)
    }
}

impl Printed {
    /// The result `member`'s wake printed into `folder`; none when it is missing, does not parse or is no object.
    fn of(folder: &Path, member: &str) -> Option<Printed> {
        let raw =
            fs::read(folder.join(format!("{}.json", FileName::of(member)?))).ok()?;
        serde_json::from_slice(&raw).ok()
    }

    /// Whether it holds no key at all.
    fn is_empty(&self) -> bool {
        self.is_error.is_absent()
            && self.result.is_absent()
            && self.session_id.is_absent()
            && self.usage.is_absent()
            && self.other.is_empty()
    }

    /// Whether claude said the run failed.
    fn is_error(&self) -> bool {
        self.is_error.typed().is_some_and(|failed| *failed)
    }

    /// What claude answered, when it is a text that is not empty.
    fn result(&self) -> Option<String> {
        self.result
            .typed()
            .filter(|result| !result.is_empty())
            .cloned()
    }

    /// The conversation the run continued in.
    fn session_id(&self) -> Option<String> {
        self.session_id.typed().cloned()
    }

    /// The tokens of context its last model call read: its input, cache reads and cache writes. A resume restores the
    /// session's counters, so the result's own totals count every earlier wake too.
    fn context(&self) -> Option<u64> {
        let last = self.usage.typed()?.iterations.typed()?.last()?.typed()?;
        [
            &last.input_tokens,
            &last.cache_read_input_tokens,
            &last.cache_creation_input_tokens,
        ]
        .iter()
        .try_fold(0_u64, |sum, tokens| sum.checked_add(*tokens.typed()?))
    }
}
