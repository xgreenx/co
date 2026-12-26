//! The rehearsal of the watcher's duties by a version, over a copy of the company's store and messages: a flood, one
//! thing told twice, a duty that never begins or a daemon that finds no rest show there, before or while the version
//! goes live. It runs beside `co version`, and a team lead is told of what it found.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fmt;
use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{self, BufRead as _, BufReader, Seek as _, SeekFrom, Write as _};
use std::iter;
use std::os::unix::fs::{DirBuilderExt as _, symlink};
use std::path::{Path, PathBuf};
use std::process::{self, Command as Process};
use std::time::{Duration, SystemTime};

use co_core::company::Settings;
use co_core::daemon::{Route, Socket, StoreId, StoreKind, ask};
use co_core::{
    At, Command, CommandRunner as _, DEVELOPER, Done, Env, HOST_SESSION, Home, IfThere as _, Refusal, Sha, System,
    TEAM_LEAD, WATCHER,
};
use co_messages::messages::record::{MessageId, Record, Sent};
use co_store::log::LogRow as _;
use co_store::roster::{self, Change, Roster};
use co_store::store::ReadStore;
use co_watch::diskspace::ABOUT_THE_DISK;
use co_watch::duty::{Duty, Records, Tell};
use co_watch::lastmerge::ASKS_OF_A_ROW;
use jiff::{Timestamp, Zoned};
use serde::{Deserialize, Serialize};

use super::fetch::Version;
use super::trial::{CALL, Running, TOOLS, Told as _};
use super::{ANSWER, BUILT, CompanyDaemon};
use crate::cmd::daemon::untaken::NOBODY_TOOK;
use crate::cmd::offer::FREE;
use crate::cmd::settings::Setting;
use crate::unwound::Unwound;

/// The rehearsals' folder under the home folder, each in one of its own: short, for the address of a daemon's socket
/// lies below it.
const FOLDER: &str = ".cache/duties";
/// How long the folder of one that failed stays.
const KEPT: Duration = Duration::from_secs(7 * 24 * 60 * 60);
/// What the copy holds of the store beside the tasks, whose folders begin with [`TASKS`].
const COPIED: [&str; 11] = [
    ".gitignore",
    "decisions",
    "gripes",
    "messages",
    "notes",
    "order",
    "passes",
    "ranks",
    "reminders",
    "research",
    "staff",
];
const TASKS: &str = "T-";
/// How the locks of a store and of a message log end, which the copy's daemon makes for itself.
const LOCK: &str = ".lock";
/// The daemon's messages in its own folder.
const MESSAGES: &str = "messages";
const LOG: &str = "events.jsonl";
/// The home of the copy's processes in its folder, and the store in that home.
const HOME: &str = "h";
const STORE: &str = "store";
/// What runs a program in a sandbox.
const SANDBOX: &str = "/usr/bin/sandbox-exec";
/// The sandbox of a rehearsal.
pub const PROFILE: &str = include_str!("duties/sandbox.sb");
/// The log of its daemon, in its folder.
const DAEMON_LOG: &str = "daemon.log";
/// How often a call is tried until a daemon answers it.
const TRIES: usize = 20;

/// How long each part of a rehearsal lasts. Nothing tells that no message comes: the time has to pass.
#[derive(Clone, Copy, Debug)]
pub struct Pace {
    /// The first passes.
    pub begins: Duration,
    /// The daemon at rest.
    pub rests: Duration,
    /// The rest, until an ask that nobody begins is told of.
    pub tells: Duration,
    /// The time between two tries to reach a daemon.
    pub again: Duration,
}

/// An ask that nobody begins is told of after ten minutes.
pub const PACE: Pace = Pace {
    begins: Duration::from_secs(60),
    rests: Duration::from_secs(8 * 60),
    tells: Duration::from_secs(3 * 60 + 30),
    again: Duration::from_secs(5),
};

/// The most messages of a rehearsal's watcher: a first pass over the copy tells what every later day would too.
const MOST: usize = 10;
/// How often one thing may be told.
const TWICE: usize = 2;
/// How the messages begin that tell of this machine, or of what no member can do in a copy.
const NOT_OF_THE_VERSION: [&str; 2] = [ABOUT_THE_DISK, NOBODY_TOOK];
/// The most a daemon at rest may take of one core, in percent.
const AT_REST: u32 = 5;

/// What was wrong in a rehearsal. It holds no words, so no caller writes the team lead's message. The version before
/// sends it to the one that has just gone live, so a kind may be added, and none is renamed or taken out.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub enum Fault {
    /// The daemon ended before its time; its log says why.
    Stopped,
    /// The rehearsal itself did not run through, which tells nothing of the version.
    Unrehearsed,
    /// The watcher sent this many messages, over [`MOST`].
    Flood(usize),
    /// Nobody was told of the ask that nobody began.
    Untold,
    /// That ask was told of this often.
    ToldAgain(usize),
    /// This many rows were asked more than twice whether they are done.
    AskedAgain(usize),
    /// This many rows were offered to one member more than twice.
    OfferedAgain(usize),
    /// This often somebody was told more than twice of the machine's disk, or of free rows that nobody took.
    Repeated(usize),
    /// The daemon at rest took this much of a core, in percent.
    Restless(u32),
    /// The watch over the runs left no record.
    NoRuns,
}

impl fmt::Display for Fault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Fault::Stopped => write!(f, "its daemon ended before its time"),
            Fault::Unrehearsed => write!(f, "the rehearsal itself did not run through"),
            Fault::Flood(sent) => write!(f, "the watcher sent {sent} messages, and {MOST} is the most"),
            Fault::Untold => write!(
                f,
                "nobody was told of an ask that nobody began: its duty did not run, or missed it"
            ),
            Fault::ToldAgain(times) => write!(f, "an ask that nobody began was told of {times} times"),
            Fault::AskedAgain(rows) => write!(
                f,
                "the owners of {rows} rows were asked more than twice whether they are done"
            ),
            Fault::OfferedAgain(offers) => write!(f, "{offers} rows were offered to one member more than twice"),
            Fault::Repeated(times) => write!(
                f,
                "{times} times somebody was told more than twice of the disk, or of free rows that nobody took"
            ),
            Fault::Restless(percent) => write!(
                f,
                "the daemon at rest took {percent} % of a core, and {AT_REST} % is the most"
            ),
            Fault::NoRuns => write!(f, "the watch over the runs left no record: its duty did not begin"),
        }
    }
}

/// What a rehearsal found, the `version.rehearsed` ask.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rehearsed {
    /// The version.
    pub version: Version,
    /// The commit it was built of.
    pub commit: Sha,
    /// What was wrong.
    pub faults: Vec<Fault>,
    /// Whether a day began meanwhile: what the watcher says by the day is then among its messages.
    pub midnight: bool,
}

impl fmt::Display for Rehearsed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Rehearsed { version, commit, .. } = self;
        if self.faults == [Fault::Unrehearsed] {
            return write!(
                f,
                "**co {version} was not rehearsed.** The rehearsal of its duties over a copy of the store did not run \
                 through, by a fault that is not the version's as far as it shows. So nobody knows whether they flood or \
                 rest; nothing says that the version is bad.\n\nIt was built of {commit}."
            );
        }
        write!(
            f,
            "**co {version} failed the rehearsal of its duties over a copy of the store.** Hold it, or go back with \
             `co version back` where it serves, until somebody has looked:"
        )?;
        for fault in &self.faults {
            write!(f, "\n- {fault}")?;
        }
        if self.midnight {
            write!(
                f,
                "\n\nA day began meanwhile, so what comes by the day is among the messages."
            )?;
        }
        write!(f, "\n\nIt was built of {commit}.")
    }
}

/// `version.rehearsed`: what a rehearsal found, from which the daemon words its message to a team lead.
pub struct RehearsedRoute;

impl Route for RehearsedRoute {
    const NAME: &'static str = "version.rehearsed";
    type Ask = Rehearsed;
    type Answer = ();
}

/// The version that a rehearsal is asked for.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Rehearse {
    /// Its number.
    pub version: Version,
    /// The commit it was built of, by which its program is found.
    pub commit: Sha,
}

/// `version.rehearse`: has the daemon rehearse the duties of a version that lies tried on this machine.
pub struct RehearseRoute;

impl Route for RehearseRoute {
    const NAME: &'static str = "version.rehearse";
    type Ask = Rehearse;
    type Answer = ();
}

/// Who rehearses the duties of a version.
pub trait Rehearses {
    /// Starts it; it goes on beside the version.
    fn rehearse(&self, asked: &Rehearse) -> Result<(), Refusal>;
}

impl Rehearses for CompanyDaemon {
    /// It waits for GitHub's word on the program too.
    fn rehearse(&self, asked: &Rehearse) -> Result<(), Refusal> {
        let socket = Socket::of(&StoreId::of(&self.tasks)?, StoreKind::Company)?;
        Ok(ask::<RehearseRoute>(&socket, asked, CALL)?)
    }
}

/// Where a team lead is told of what a rehearsal found.
pub trait TellLead {
    /// Tells one of `rehearsed`.
    fn tell(&self, rehearsed: &Rehearsed) -> Result<(), Refusal>;
}

impl TellLead for CompanyDaemon {
    fn tell(&self, rehearsed: &Rehearsed) -> Result<(), Refusal> {
        let socket = Socket::of(&StoreId::of(&self.tasks)?, StoreKind::Company)?;
        Ok(ask::<RehearsedRoute>(&socket, rehearsed, ANSWER)?)
    }
}

/// A company whose versions rehearse the duties.
pub struct Company<'a> {
    /// The home folder, which holds the daemon's messages and the rehearsals.
    pub home: &'a Home,
    /// The company's store.
    pub store: &'a Path,
    /// How long a rehearsal lasts.
    pub pace: Pace,
}

impl Company<'_> {
    /// Has `program` run the duties over a copy, and tells a team lead by `lead` of what was wrong: what it found, in
    /// words. The folder of one that found something stays.
    pub fn rehearse(
        &self,
        version: Version,
        commit: Sha,
        program: &Path,
        lead: &dyn TellLead,
    ) -> Result<String, Refusal> {
        let folder = self.home.path().join(FOLDER).join(process::id().to_string());
        let today = || Zoned::now().date();
        let began = today();
        let laid = Copy::lay(self, program, &folder).map_err(Broken::Rehearsal);
        let found = laid.and_then(|copy| copy.faults(self.pace));
        let (faults, why) = match found {
            Ok((faults, _)) if faults.is_empty() => {
                fs::remove_dir_all(&folder).map_err(|e| Refusal::new(format!("{}: {e}", folder.display())))?;
                return Ok(format!("co {version} passed the rehearsal of its duties\n"));
            }
            Ok((faults, said)) => (faults, format!("What the watcher said:\n{said}")),
            Err(Broken::Daemon(why)) => (vec![Fault::Stopped], format!("{why}\n")),
            Err(Broken::Rehearsal(why)) => (vec![Fault::Unrehearsed], format!("{why}\n")),
        };
        let rehearsed = Rehearsed {
            version,
            commit,
            faults,
            midnight: today() != began,
        };
        // Once: the ask waits out a daemon that starts anew, and one without an answer may have been told all the same.
        let told = match lead.tell(&rehearsed) {
            Ok(()) => String::new(),
            Err(e) => format!("no team lead was told: {e}\n"),
        };
        Err(Refusal::new(format!(
            "{rehearsed}\n{why}{told}its folder stays for a week: {}",
            folder.display()
        )))
    }
}

/// Why a rehearsal has no answer.
enum Broken {
    /// The daemon under rehearsal ended by itself.
    Daemon(Refusal),
    /// Something of the rehearsal failed.
    Rehearsal(Refusal),
}

impl From<Refusal> for Broken {
    fn from(why: Refusal) -> Broken {
        Broken::Rehearsal(why)
    }
}

/// A copy of the store in a home of its own, beside a checkout that holds the program and its tables.
struct Copy {
    /// The rehearsal's folder, its links resolved: the sandbox matches what the kernel resolves.
    folder: PathBuf,
    /// git's own program: the system's is another one that starts it.
    git: PathBuf,
    /// The folder of the programs that git starts.
    core: PathBuf,
    /// The home of whoever rehearses, none of which the sandbox reads but the copy.
    owner: PathBuf,
    /// The copy's store, by which its daemon names its own folder.
    id: StoreId,
    /// The signals that end the rehearsal, so that none of its processes outlives it.
    unwound: Unwound,
}

impl Copy {
    /// Lays the copy for `company` in `folder`: `program`, its settings and its tables, then the parts of the store that
    /// [`COPIED`] names, and the messages.
    fn lay(company: &Company<'_>, program: &Path, folder: &Path) -> Result<Copy, Refusal> {
        let at = |e: io::Error| Refusal::new(format!("{}: {e}", folder.display()));
        let unwound = Unwound::hold().map_err(at)?;
        fs::remove_dir_all(folder).if_there().map_err(at)?;
        DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(folder)
            .map_err(at)?;
        let folder = folder.canonicalize().map_err(at)?;
        let git = Env::current().real_tool("git", &folder).display().to_string();
        let git = Command::new([git, "--exec-path".to_owned()], CALL).env(Env::current().real());
        let git = System::default().run(&git).and_then(Done::checked)?.stdout;
        let core = PathBuf::from(String::from_utf8_lossy(&git).trim())
            .canonicalize()
            .map_err(at)?;
        let store = folder.join(HOME).join(STORE);
        fs::create_dir_all(&store).map_err(at)?;
        let copy = Copy {
            git: core.join("git").canonicalize().map_err(at)?,
            core,
            owner: company.home.path().canonicalize().map_err(at)?,
            id: StoreId::of(&store)?,
            folder,
            unwound,
        };
        copy.lay_program(program).map_err(at)?;
        copy.commits(&copy.checkout(), "main", BUILT)?;
        copy.git(&copy.checkout(), &["update-ref", "refs/remotes/origin/main", "HEAD"])?;
        copy.lay_store(company.store).map_err(at)?;
        if Roster::of(&ReadStore::folder(&store))?.full_hold().is_some() {
            copy.lift().map_err(at)?;
        }
        copy.commits(&store, "tasks", ".")?;
        let messages = company.home.state_dir(&StoreId::of(company.store)?).join(MESSAGES);
        messages
            .copy_into(&copy.state().join(MESSAGES))
            .if_there()
            .map_err(at)?;
        Ok(copy)
    }

    fn checkout(&self) -> PathBuf {
        self.folder.join("co")
    }

    fn program(&self) -> PathBuf {
        self.checkout().join("bin/co")
    }

    /// The program as a member's session runs it: the daemon knows a claude by the name of its file.
    fn member(&self) -> PathBuf {
        self.program().with_file_name("claude")
    }

    fn home(&self) -> Home {
        Home::at(self.folder.join(HOME))
    }

    /// The own folder of its daemon.
    fn state(&self) -> PathBuf {
        self.home().state_dir(&self.id)
    }

    fn store(&self) -> PathBuf {
        self.home().path().join(STORE)
    }

    fn lay_program(&self, program: &Path) -> io::Result<()> {
        let bin = self.checkout().join("bin");
        fs::create_dir_all(&bin)?;
        for file in [self.program(), self.member()] {
            fs::copy(program, &file)?;
            fs::copy(Settings::beside(program), Settings::beside(&file))?;
        }
        symlink(&self.git, bin.join("git"))?;
        let tables = program.parent().and_then(Path::parent).unwrap_or(program).join(BUILT);
        tables.copy_into(&self.checkout().join(BUILT))
    }

    fn lay_store(&self, from: &Path) -> io::Result<()> {
        let (home, store) = (self.home(), self.store());
        for folder in [home.claude_sessions(), home.watcher()] {
            fs::create_dir_all(folder)?;
        }
        let names = fs::read_dir(from)?.map(|entry| Ok(entry?.file_name()));
        let copied = names.filter(|name: &io::Result<OsString>| {
            let named = name.as_ref().map(|name| name.to_str());
            named.map_or(true, |name| {
                name.is_some_and(|name| name.starts_with(TASKS) || COPIED.contains(&name))
            })
        });
        from.copy_each(copied, &store)
    }

    /// Ends the owner's hold of the copy, under which no duty runs.
    fn lift(&self) -> io::Result<()> {
        let lifted = Change::Lifted {
            at: At::from(Timestamp::now()),
            entry: "rehearsal".to_owned(),
            words: "The hold ends in the copy.".to_owned(),
            stops: None,
        };
        let log = self.store().join(roster::FOLDER).join(LOG);
        writeln!(OpenOptions::new().append(true).open(log)?, "{}", lifted.line()?)
    }

    /// The whole environment of its processes: nothing of the caller's.
    fn env(&self) -> Env {
        let path = format!("{}:{TOOLS}", self.checkout().join("bin").display());
        let set = [
            ("HOME", self.home().path().display().to_string()),
            ("PATH", path),
            ("LANG", "en_US.UTF-8".to_owned()),
        ];
        Env(set.map(|(name, value)| (name.into(), value.into())).into())
    }

    fn git(&self, folder: &Path, args: &[&str]) -> Result<(), Refusal> {
        let git = self.git.display().to_string();
        let argv = iter::once(git).chain(args.iter().map(|&arg| arg.to_owned()));
        let git = Command::new(argv, CALL).cwd(folder).env(self.env());
        System::default().run(&git).and_then(Done::checked)?;
        Ok(())
    }

    /// Makes `folder` a repository on `branch` whose one commit holds `what` of it. It names an author, for the daemon
    /// commits to the store too: an offer it can't record goes out again and again.
    fn commits(&self, folder: &Path, branch: &str, what: &str) -> Result<(), Refusal> {
        self.git(folder, &["init", "--quiet", "--initial-branch", branch])?;
        self.git(folder, &["config", "user.name", "rehearsal"])?;
        self.git(folder, &["config", "user.email", "rehearsal@localhost"])?;
        self.git(folder, &["add", "--all", "--", what])?;
        self.git(folder, &["commit", "--quiet", "--message", "copy"])
    }

    /// The words that start `program` in the sandbox.
    fn sandboxed(&self, program: &Path) -> Vec<String> {
        let set = [
            ("HOME", self.home().path().to_owned()),
            ("OWNER", self.owner.clone()),
            ("CHECKOUT", self.checkout()),
            ("PROGRAM", self.program()),
            ("MEMBER", self.member()),
            ("GIT", self.git.clone()),
            ("CORE", self.core.clone()),
        ];
        let set = set.map(|(name, path)| ["-D".to_owned(), format!("{name}={}", path.display())]);
        let begins = [SANDBOX, "-p", PROFILE].map(str::to_owned);
        let ends = [program.display().to_string()];
        begins
            .into_iter()
            .chain(set.into_iter().flatten())
            .chain(ends)
            .collect()
    }

    /// Serves the copy, has a team lead ask a developer, and reads what the watcher said by the end: what was wrong, and
    /// what it said.
    fn faults(&self, pace: Pace) -> Result<(Vec<Fault>, Said), Broken> {
        let log = self.state().join(MESSAGES).join(LOG);
        let unread = |e: io::Error| Refusal::new(format!("{}: {e}", log.display()));
        // A company that sent no message yet has no log; the daemon starts one.
        let before = fs::metadata(&log)
            .if_there()
            .map_err(unread)?
            .map_or(0, |log| log.len());
        let words = self.sandboxed(&self.program());
        let mut daemon = Process::new(SANDBOX);
        daemon
            .args(words.iter().skip(1))
            .args(["daemon", "--rehearse", "--tasks"])
            .arg(self.store())
            .current_dir(self.home().path())
            .env_clear()
            .envs(self.env().0);
        let name = "co daemon --rehearse".to_owned();
        let mut daemon = Running::start(name, daemon, &self.folder.join(DAEMON_LOG), &self.unwound)?;
        let served = self.serves(&mut daemon, pace);
        let (asked, restless) = served.map_err(|why| match daemon.has_ended() {
            true => Broken::Daemon(why),
            false => Broken::Rehearsal(why),
        })?;
        drop(daemon);
        let said = Said::since(&log, before).map_err(unread)?;
        let mut faults = said.faults(asked);
        faults.extend(restless);
        // A company that watches no runs has no such record.
        let watched = self.checkout().join(BUILT).join(Setting::Runs.file()).exists();
        let records = Records::of(&self.home(), &self.id);
        if watched && !records.folder.join("runs.json").exists() {
            faults.push(Fault::NoRuns);
        }
        Ok((faults, said))
    }

    /// The ask of the first team lead to the first developer, once the daemon has read the messages.
    fn asked(&self, daemon: &mut Running<'_>, again: Duration) -> Result<MessageId, Refusal> {
        let roster = Roster::of(&ReadStore::folder(self.store()))?;
        let first = |role: &str| {
            let member = roster.members().iter().find(|member| member.role == role);
            member.ok_or_else(|| Refusal::new(format!("the copy's staff has no {role}")))
        };
        let (lead, developer) = (first(TEAM_LEAD)?, first(DEVELOPER)?);
        for _ in 1..TRIES {
            if self.call(&lead.session, &["msg", "inbox"], "")?.succeeded() {
                break;
            }
            daemon.runs(again)?;
        }
        let send = ["msg", "send", &developer.session, "--body-file", "-"];
        let done = self.call(&lead.session, &send, "The rehearsal asks: is anybody there?\n")?;
        let told = done.told();
        let id = told.lines().find_map(|line| line.strip_prefix("sent "));
        id.and_then(|rest| rest.split_whitespace().next()?.parse().ok())
            .ok_or_else(|| Refusal::new(format!("the rehearsal's ask was not taken: {told}")))
    }

    /// Lets `daemon` serve for its time: the ask that nobody began, and what it took too much of at rest.
    fn serves(&self, daemon: &mut Running<'_>, pace: Pace) -> Result<(MessageId, Option<Fault>), Refusal> {
        daemon.until(&["co daemon: serving on "])?;
        let asked = self.asked(daemon, pace.again)?;
        daemon.runs(pace.begins)?;
        let began = Worked::of(daemon)?;
        daemon.runs(pace.rests)?;
        let rested = Worked::of(daemon)?;
        daemon.runs(pace.tells)?;
        Ok((asked, rested.since(began).restless(pace.rests)))
    }

    /// Runs `co <args>` in the sandbox as the session `session` does, `input` on its standard input.
    fn call(&self, session: &str, args: &[&str], input: &str) -> Result<Done, Refusal> {
        let shell = ["/bin/sh", "-c", include_str!("trial/member.sh"), "sh"].map(str::to_owned);
        let args = args.iter().map(|arg| (*arg).to_owned());
        let argv = shell.into_iter().chain(self.sandboxed(&self.member())).chain(args);
        let mut env = self.env();
        env.0.insert("CO_STORE".into(), self.store().into());
        env.0.insert(HOST_SESSION.into(), session.into());
        let call = Command::new(argv, CALL).cwd(self.home().path()).env(env).input(input);
        Ok(System::default().run(&call)?)
    }
}

/// A folder or a file that a copy takes: what is a link, or a lock, stays behind.
pub trait CopyInto {
    /// Copies this file or folder to `to`.
    fn copy_into(&self, to: &Path) -> io::Result<()>;
    /// Copies those of `names` in this folder into the folder `to`. One that is gone by now is passed over: whoever
    /// writes a file anew lays it beside the old one for a moment.
    fn copy_each(&self, names: impl IntoIterator<Item = io::Result<OsString>>, to: &Path) -> io::Result<()>;
}

impl CopyInto for Path {
    fn copy_into(&self, to: &Path) -> io::Result<()> {
        let kind = fs::symlink_metadata(self)?.file_type();
        if kind.is_file() {
            return fs::copy(self, to).map(drop);
        }
        if !kind.is_dir() {
            return Ok(());
        }
        let entries = fs::read_dir(self)?;
        fs::create_dir_all(to)?;
        self.copy_each(entries.map(|entry| Ok(entry?.file_name())), to)
    }

    fn copy_each(&self, names: impl IntoIterator<Item = io::Result<OsString>>, to: &Path) -> io::Result<()> {
        for name in names {
            let name = name?;
            if !name.to_string_lossy().ends_with(LOCK) {
                self.join(&name).copy_into(&to.join(&name)).if_there()?;
            }
        }
        Ok(())
    }
}

/// The processor time that a process took so far.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Worked(pub Duration);

impl Worked {
    /// That of `running`, as `ps` prints it: `1:02:03`, or `2:03.45`.
    fn of(running: &Running<'_>) -> Result<Worked, Refusal> {
        let ps = ["/bin/ps", "-o", "time=", "-p", &running.pid().to_string()].map(str::to_owned);
        let said = System::default()
            .run(&Command::new(ps, CALL))
            .and_then(Done::checked)?
            .stdout;
        let said = String::from_utf8_lossy(&said);
        let seconds = said
            .trim()
            .split(':')
            .try_fold(0.0, |sum, part| part.parse::<f64>().ok().map(|part| sum * 60.0 + part));
        let time = seconds.and_then(|seconds| Duration::try_from_secs_f64(seconds).ok());
        time.map(Worked)
            .ok_or_else(|| Refusal::new(format!("ps tells no processor time: {said:?}")))
    }

    /// What it took since `before`.
    pub fn since(self, before: Worked) -> Worked {
        Worked(self.0.saturating_sub(before.0))
    }

    /// The fault of a daemon that took this at rest for `time`.
    pub fn restless(self, time: Duration) -> Option<Fault> {
        let percent = self.0.as_millis() * 100 / time.as_millis().max(1);
        let percent = u32::try_from(percent).unwrap_or(u32::MAX);
        (percent > AT_REST).then_some(Fault::Restless(percent))
    }
}

/// The messages that the watcher sent.
#[derive(Debug)]
pub struct Said(Vec<Sent>);

impl Said {
    /// Those in the log at `log` after its first `before` bytes.
    fn since(log: &Path, before: u64) -> io::Result<Said> {
        let mut file = File::open(log)?;
        file.seek(SeekFrom::Start(before))?;
        let mut records = Vec::new();
        for line in BufReader::new(file).lines() {
            records.push(serde_json::from_str(&line?)?);
        }
        Ok(Said::of(records))
    }

    /// Those among `records`.
    pub fn of(records: impl IntoIterator<Item = Record>) -> Said {
        let sent = records.into_iter().filter_map(|record| match record {
            Record::Sent(sent) if sent.sender == WATCHER => Some(sent),
            _ => None,
        });
        Said(sent.collect())
    }

    /// What is wrong with them, where `asked` is the ask that nobody began. A first pass asks each row whose requests are
    /// all merged once more whether it is done, and each free row goes to members until one takes it: both grow with the
    /// plans, so they count apart. So do [`NOT_OF_THE_VERSION`].
    pub fn faults(&self, asked: MessageId) -> Vec<Fault> {
        let asked = asked.to_string();
        let mut rows: BTreeMap<&str, usize> = BTreeMap::new();
        let mut offers: BTreeMap<(&str, &str), usize> = BTreeMap::new();
        let mut repeats: BTreeMap<(&str, &str), usize> = BTreeMap::new();
        let (mut told, mut others) = (0, 0);
        for sent in &self.0 {
            if sent.names(&asked) {
                told += 1;
            } else if let Some((row, _)) = sent
                .text
                .strip_prefix(ASKS_OF_A_ROW)
                .and_then(|rest| rest.split_once(" is merged"))
            {
                *rows.entry(row).or_default() += 1;
            } else if let Some((row, _)) = sent.text.split_once(FREE) {
                *offers.entry((row, &sent.address)).or_default() += 1;
            } else if let Some(kind) = NOT_OF_THE_VERSION.into_iter().find(|kind| sent.text.starts_with(kind)) {
                *repeats.entry((kind, &sent.address)).or_default() += 1;
            } else {
                others += 1;
            }
        }
        let again = rows.values().filter(|times| **times > TWICE).count();
        let offered = offers.values().filter(|times| **times > TWICE).count();
        let repeated = repeats.values().filter(|times| **times > TWICE).count();
        [
            (others > MOST).then_some(Fault::Flood(others)),
            (told == 0).then_some(Fault::Untold),
            (told > TWICE).then_some(Fault::ToldAgain(told)),
            (again > 0).then_some(Fault::AskedAgain(again)),
            (offered > 0).then_some(Fault::OfferedAgain(offered)),
            (repeated > 0).then_some(Fault::Repeated(repeated)),
        ]
        .into_iter()
        .flatten()
        .collect()
    }
}

impl fmt::Display for Said {
    /// Each message by its time, whom it went to and its first line.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.iter().try_for_each(|sent| {
            let first = sent.text.lines().next().unwrap_or_default();
            writeln!(f, "- {} to {}: {first}", sent.at, sent.address)
        })
    }
}

/// Whether a message names another.
trait Names {
    fn names(&self, id: &str) -> bool;
}

impl Names for Sent {
    fn names(&self, id: &str) -> bool {
        self.text
            .split(|c: char| !c.is_ascii_alphanumeric() && c != '-')
            .any(|word| word == id)
    }
}

/// Takes away the folder of each rehearsal that failed longer than [`KEPT`] ago. It tells nobody.
pub struct OldRehearsals {
    /// The rehearsals' folder.
    folder: PathBuf,
}

impl OldRehearsals {
    /// Those under `home`.
    pub fn of(home: &Home) -> OldRehearsals {
        OldRehearsals {
            folder: home.path().join(FOLDER),
        }
    }
}

impl Duty for OldRehearsals {
    const NAME: &'static str = "old-rehearsals";
    type Told = ();
    type Error = io::Error;

    fn every(&self, _now: Timestamp) -> Duration {
        Duration::from_secs(60 * 60)
    }

    fn pass(&mut self, _told: &mut (), now: Timestamp) -> io::Result<Vec<Tell>> {
        let now = SystemTime::from(now);
        for entry in fs::read_dir(&self.folder).if_there()?.into_iter().flatten() {
            let entry = entry?;
            let laid = entry.metadata()?.modified()?;
            if now.duration_since(laid).is_ok_and(|age| age > KEPT) {
                fs::remove_dir_all(entry.path())?;
            }
        }
        Ok(Vec::new())
    }
}
