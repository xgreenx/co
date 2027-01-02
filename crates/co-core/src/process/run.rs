//! Running a command with a deadline: one given up on is told to end before it is killed, so git removes its lock
//! files, which would stop every later git.

use std::{
    io::{
        self,
        Read,
    },
    os::{
        fd::{
            AsRawFd,
            BorrowedFd,
        },
        unix::process::{
            CommandExt,
            ExitStatusExt,
        },
    },
    path::{
        Path,
        PathBuf,
    },
    process::{
        Child,
        ChildStderr,
        ChildStdout,
        Command as Spawn,
        Stdio,
    },
    sync::{
        OnceLock,
        mpsc,
    },
    thread,
    time::{
        Duration,
        Instant,
    },
};

use command_fds::{
    CommandFdExt,
    FdMapping,
};
use rustix::{
    io::Errno,
    process::{
        Pid as RawPid,
        Signal,
        WaitId,
        WaitIdOptions,
        kill_process,
        kill_process_group,
        waitid,
    },
};

use super::{
    Env,
    GitVersion,
    LeadsGroup as _,
    Pid,
    alone::StartsAlone as _,
    said::{
        Said,
        Say,
    },
};
use crate::{
    Sha,
    refusal::Refuses,
};

/// How long a command given up on has to end once told.
const GRACE: Duration = Duration::from_secs(5);

/// A command to run: its argv, folder, environment, standard input and deadline. It borrows a held lock's
/// descriptor, so it cannot outlive the descriptor the lock was taken on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Command<'lock> {
    argv: Vec<String>,
    cwd: Option<PathBuf>,
    env: Option<Env>,
    said: Option<Said>,
    held: Option<Held<'lock>>,
    /// How much of each output is read, for a guest.
    guest: Option<u64>,
    /// What its standard output is, and the most bytes that may take.
    most: Option<(&'static str, u64)>,
    deadline: Duration,
}

/// A descriptor a command's child holds open, at the same number, for as long as it runs: the store lock, so a
/// writer killed while its git runs leaves the lock held until that git ends.
#[derive(Clone, Copy, Debug)]
struct Held<'lock>(BorrowedFd<'lock>);

impl PartialEq for Held<'_> {
    fn eq(&self, other: &Held<'_>) -> bool {
        self.0.as_raw_fd() == other.0.as_raw_fd()
    }
}

impl Eq for Held<'_> {}

impl<'lock> Command<'lock> {
    /// `argv`, given up on past `deadline`.
    pub fn new(
        argv: impl IntoIterator<Item = String>,
        deadline: Duration,
    ) -> Command<'lock> {
        Command {
            argv: argv.into_iter().collect(),
            cwd: None,
            env: None,
            said: None,
            held: None,
            guest: None,
            most: None,
            deadline,
        }
    }

    /// The switches of a git that runs none of the repository's hooks and takes neither its attributes nor its settings on
    /// changed files, line ends, signatures and upkeep. A pattern among the paths stays one.
    pub const STEADY: [&'static str; 17] = [
        // The repository's own settings by which git takes a changed file for an unchanged one.
        "-c",
        "core.fsmonitor=false",
        "-c",
        "core.trustctime=true",
        "-c",
        "core.checkStat=default",
        // What is committed is the file's own bytes, whatever attributes or line ends are set: the empty tree has none.
        "--attr-source=4b825dc642cb6eb9a060e54bf8d69288fbee4904",
        "-c",
        "core.attributesFile=/dev/null",
        "-c",
        "core.autocrlf=false",
        // The clone's hooks would edit a write after its check, or wait for the lock it holds.
        "-c",
        "core.hooksPath=/dev/null",
        // A signature asks a person for their key, and the write would hold the store until they answer.
        "-c",
        "commit.gpgsign=false",
        // Upkeep is the publisher's: one that git starts by itself runs on in the background with the store lock.
        "-c",
        "maintenance.auto=false",
    ];

    /// git with `args` and the switches of [`Command::STEADY`], given up on past `deadline`.
    pub fn steady_git(args: &[&str], deadline: Duration) -> Command<'lock> {
        Command::git(Command::STEADY.iter().chain(args), deadline)
    }

    /// [`Command::steady_git`] that lays the files of a checkout as its project has them: by the attributes of the commit
    /// `attributes`, and with `line_ends` as `core.autocrlf`. Neither starts a program; a filter that they name does.
    pub fn laying_git(
        attributes: &str,
        line_ends: &str,
        args: &[&str],
        deadline: Duration,
    ) -> Command<'lock> {
        let attributes = format!("--attr-source={attributes}");
        let line_ends = format!("core.autocrlf={line_ends}");
        let own = [attributes.as_str(), "-c", &line_ends];
        Command::git(Command::STEADY.iter().chain(&own).chain(args), deadline)
    }

    /// The same; a git with the switches of [`Command::STEADY`], which fetches nothing that its repository lacks and takes
    /// no object that it names in the place of another.
    pub(crate) fn steadied(&self) -> Command<'lock> {
        let mut steady = self.clone();
        if steady.argv.first().is_some_and(|program| program == "git") {
            let switches = Command::STEADY.map(str::to_owned);
            steady.argv.splice(1..1, switches);
            let env = steady.env.get_or_insert_with(Env::current);
            for name in ["GIT_NO_LAZY_FETCH", "GIT_NO_REPLACE_OBJECTS"] {
                env.0.insert(name.into(), "1".into());
            }
        }
        steady
    }

    /// The same git, asked for its version alone.
    pub(crate) fn asks_version(&self) -> Command<'lock> {
        let mut asks = self.clone();
        asks.argv = ["git", "version"].map(str::to_owned).into();
        asks.said = None;
        asks
    }

    /// git with `args`, given up on past `deadline`.
    pub fn git(
        args: impl IntoIterator<Item = impl AsRef<str>>,
        deadline: Duration,
    ) -> Command<'lock> {
        let args = args.into_iter().map(|arg| arg.as_ref().to_owned());
        Command::new(["git".to_owned()].into_iter().chain(args), deadline)
    }

    /// Run in `cwd`.
    pub fn cwd(mut self, cwd: impl AsRef<Path>) -> Command<'lock> {
        self.cwd = Some(cwd.as_ref().to_path_buf());
        self
    }

    /// Run with `env` alone.
    pub fn env(mut self, env: Env) -> Command<'lock> {
        self.env = Some(env);
        self
    }

    /// Run with `input` on its standard input; without, its standard input is empty.
    pub fn input(mut self, input: impl Into<Vec<u8>>) -> Command<'lock> {
        self.said = Some(Said::from(input.into()));
        self
    }

    /// Run in a talk: `next` tells what is said on its standard input by all it answered on its standard output so far,
    /// first by nothing. It takes the place of an input.
    pub fn talk(
        mut self,
        next: impl Fn(&[u8]) -> Say + Send + Sync + 'static,
    ) -> Command<'lock> {
        self.said = Some(Said::talk(next));
        self
    }

    /// Run with `lock` open in the child, at the same number, and in no other child. The child
    /// shares the lock's open file, so a `flock` on it stays held while the child runs, whatever becomes of this
    /// process; the command itself keeps no copy, so the lock frees once the child ends and the caller closes it.
    pub fn hold(mut self, lock: BorrowedFd<'lock>) -> Command<'lock> {
        self.held = Some(Held(lock));
        self
    }

    /// Run as a guest, a program that others write: all it starts ends with it, whether it exits or is given up on, but
    /// for what leaves its process group, and only the first `longest` bytes are kept of its standard output and
    /// as many of its standard error.
    pub fn guest(mut self, longest: u64) -> Command<'lock> {
        self.guest = Some(longest);
        self
    }

    /// Whether it runs as a guest, and so leads a process group.
    pub(crate) fn is_guest(&self) -> bool {
        self.guest.is_some()
    }

    /// Refuse its standard output, which holds `what`, past `most` bytes: the run ends as [`RunError::TooMuch`], and no more
    /// than that is held of it.
    pub fn at_most(mut self, what: &'static str, most: u64) -> Command<'lock> {
        self.most = Some((what, most));
        self
    }

    /// The same command, given up on past `deadline`.
    pub fn ends_within(mut self, deadline: Duration) -> Command<'lock> {
        self.deadline = deadline;
        self
    }

    /// Its arguments.
    pub fn argv(&self) -> &[String] {
        &self.argv
    }

    /// The same command with `argv` in place of its own.
    pub fn with_argv(mut self, argv: impl IntoIterator<Item = String>) -> Command<'lock> {
        self.argv = argv.into_iter().collect();
        self
    }

    /// How long it may run before it is ended.
    pub fn deadline(&self) -> Duration {
        self.deadline
    }

    pub(crate) fn program(&self) -> String {
        self.argv.first().cloned().unwrap_or_default()
    }
}

/// A command that ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Done {
    /// Its program.
    pub program: String,
    /// Its exit code; none when a signal ended it.
    pub code: Option<i32>,
    /// The signal that ended it.
    pub signal: Option<i32>,
    /// What it wrote to standard output.
    pub stdout: Vec<u8>,
    /// What it wrote to standard error.
    pub stderr: Vec<u8>,
}

impl Done {
    /// Whether it exited 0.
    pub fn succeeded(&self) -> bool {
        self.code == Some(0)
    }

    /// What it wrote to standard error, as text and trimmed: why it failed, in its own words.
    pub fn said(&self) -> String {
        String::from_utf8_lossy(&self.stderr).trim().to_owned()
    }

    /// Itself when it exited 0, else the failure.
    pub fn checked(self) -> Result<Done, RunError> {
        if self.succeeded() {
            return Ok(self);
        }
        Err(RunError::Failed {
            stderr: self.said(),
            program: self.program,
            code: self.code,
        })
    }
}

/// Why a command gave no answer.
#[derive(Debug, thiserror::Error)]
pub enum RunError {
    /// It did not start.
    #[error("{program} did not start: {source}")]
    Spawn {
        /// The program.
        program: String,
        /// Why.
        source: io::Error,
    },
    /// It ran past its deadline and was ended.
    #[error("{program} ran past {deadline:?} and was ended")]
    Timeout {
        /// The program.
        program: String,
        /// Its deadline.
        deadline: Duration,
    },
    /// It exited other than 0.
    #[error("{program} exited {code:?}: {stderr}")]
    Failed {
        /// The program.
        program: String,
        /// Its exit code; none for a signal.
        code: Option<i32>,
        /// What it wrote to standard error.
        stderr: String,
    },
    /// The git that was started is older than [`GitVersion::OLDEST`], and can't read what `co` asks of it.
    #[error(
        "git {0} is too old, co needs {oldest} or later: where it is Apple's, update Xcode or its command line tools",
        oldest = GitVersion::OLDEST
    )]
    OldGit(GitVersion),
    /// It was ended because it took more than it may, and would the next time.
    #[error("error: {0}")]
    PastBound(String),
    /// What it tells takes more than its reader holds, and would the next time.
    #[error("{what} take more than {} MB", .most >> 20)]
    TooMuch {
        /// What it tells.
        what: &'static str,
        /// The most bytes of it.
        most: u64,
    },
    /// Git read nothing of a clone that others write, for it starts in a sandbox alone.
    #[error("{} is not read, for git starts there in a sandbox alone: {why}", .clone.display())]
    Unread {
        /// The clone.
        clone: PathBuf,
        /// Why the sandbox did not start.
        why: String,
    },
    /// Git lists a file of a commit whose content the clone does not hold.
    #[error("the clone holds no content of {file}, which {commit} lists")]
    Lacks {
        /// The file.
        file: String,
        /// The commit, or its tree.
        commit: Sha,
    },
    /// Git failed in a clone that was made without all files of the commits it was asked about, as `--filter=blob:none` makes
    /// one. None is fetched there, since a clone's settings can name the program that fetches.
    #[error(
        "git did not answer: {said}\nThe clone at {} was made without all of its files. `git fetch --refetch --no-filter` in it \
         fetches them all at once; then ask again.",
        .clone.display()
    )]
    Partial {
        /// The clone.
        clone: PathBuf,
        /// What git wrote to standard error.
        said: String,
    },
    /// The daemon that started it ended it, as that ended itself: it tells nothing of the program.
    #[error("{program} was ended with the daemon that started it")]
    Left {
        /// The program.
        program: String,
    },
    /// Waiting on it failed.
    #[error("waiting on {program} failed: {source}")]
    Wait {
        /// The program.
        program: String,
        /// Why.
        source: io::Error,
    },
}

impl Refuses for RunError {}

/// What runs commands: the system, or a double in a test.
pub trait CommandRunner {
    /// Runs `command` to its end, or ends it past its deadline.
    fn run(&self, command: &Command) -> Result<Done, RunError>;
}

/// The system's processes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct System {
    /// How long a command given up on has to end once told, before it is killed.
    pub grace: Duration,
}

impl Default for System {
    fn default() -> System {
        System { grace: GRACE }
    }
}

impl CommandRunner for System {
    fn run(&self, command: &Command) -> Result<Done, RunError> {
        self.run_noted(command, |_| {})
    }
}

impl System {
    /// [`CommandRunner::run`], with its process told to `started` as soon as it runs.
    pub fn run_noted(
        &self,
        command: &Command,
        started: impl FnOnce(Pid),
    ) -> Result<Done, RunError> {
        let program = command.program();
        let mut child = self.spawn(command).map_err(|source| RunError::Spawn {
            program: program.clone(),
            source,
        })?;
        started(Pid(child.id().cast_signed()));
        let until = Instant::now() + command.deadline;
        let said =
            Background::start(command.said.clone().map(|said| said.to(&mut child)));
        let longest = command.guest.unwrap_or(u64::MAX);
        // One byte past the limit tells that there is more.
        let told = command
            .most
            .map_or(longest, |(_, most)| longest.min(most + 1));
        let stdout = Background::start(child.stdout.take().map(|pipe| pipe.drain(told)));
        let stderr =
            Background::start(child.stderr.take().map(|pipe| pipe.drain(longest)));
        let exited = Exited::watch(&child);
        let ended = match exited.exit_within(command.deadline) {
            Some(ended) => ended,
            None => {
                self.end(&mut child, &exited, command.guest.is_some());
                ENDED.get().inspect(|hear| hear(child.id()));
                drop(child.wait());
                return Err(RunError::Timeout {
                    program,
                    deadline: command.deadline,
                });
            }
        };
        ended.map_err(|source| RunError::Wait {
            program: program.clone(),
            source,
        })?;
        if command.guest.is_some() {
            // The leader is unreaped, so the group's number is still its own.
            child.kill_group();
        }
        ENDED.get().inspect(|hear| hear(child.id()));
        let status = child.wait().map_err(|source| RunError::Wait {
            program: program.clone(),
            source,
        })?;
        // A process the command left behind can hold its pipes open past its exit, so the deadline bounds them too.
        let timeout = || RunError::Timeout {
            program: program.clone(),
            deadline: command.deadline,
        };
        let talked = said.within(until).ok_or_else(timeout)?.flatten();
        let stdout = stdout.within(until).ok_or_else(timeout)?;
        let stderr = stderr.within(until).ok_or_else(timeout)?;
        if let Some((what, most)) = command.most
            && stdout.as_ref().is_some_and(|told| told.len() as u64 > most)
        {
            return Err(RunError::TooMuch { what, most });
        }
        Ok(Done {
            program,
            code: status.code(),
            signal: status.signal(),
            stdout: talked.or(stdout).unwrap_or_default(),
            stderr: stderr.unwrap_or_default(),
        })
    }
}

/// Hears of each command that ended, by its pid, which is still its own.
static ENDED: OnceLock<fn(u32)> = OnceLock::new();

/// Asked on the thread that runs a command: what does the work of a thread beside it, and counts it for this one.
type Meter = fn() -> Box<dyn FnOnce(&mut dyn FnMut()) + Send>;

static BESIDE: OnceLock<Meter> = OnceLock::new();

impl System {
    /// Has `hear` told of each command that ends from now on; the first one given stays.
    pub fn tell_ended(hear: fn(u32)) {
        ENDED.get_or_init(|| hear);
    }

    /// Has `meter` count the threads that wait on a command or read it, from now on; the first one given stays.
    pub fn count_beside(meter: Meter) {
        BESIDE.get_or_init(|| meter);
    }

    /// The answer of `work`, which runs on a thread of its own and is counted before the answer comes.
    fn beside<T: Send + 'static>(
        work: impl FnOnce() -> T + Send + 'static,
    ) -> mpsc::Receiver<T> {
        let counts = BESIDE.get().map(|meter| meter());
        let (send, answer) = mpsc::channel();
        thread::spawn(move || {
            let (mut work, mut said) = (Some(work), None);
            let mut works = || said = work.take().map(|work| work());
            match counts {
                Some(counts) => counts(&mut works),
                None => works(),
            }
            said.map(|said| send.send(said))
        });
        answer
    }

    fn spawn(&self, command: &Command) -> io::Result<Child> {
        let (program, args) = command.argv.split_first().ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "an empty argv")
        })?;
        // The standard library forks for a bare name beside an environment: 32 ms with 300 MB held, 6 by a path.
        let cwd = command.cwd.as_deref().unwrap_or(Path::new(""));
        let bare = command.env.as_ref().filter(|_| !program.contains('/'));
        let path = bare.and_then(|env| {
            env.on_path(program, cwd)
                .next()
                .filter(|path| path.is_absolute())
        });
        let mut child = Spawn::new(path.as_deref().unwrap_or(Path::new(program)));
        child
            .args(args)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        child.arg0(program);
        child.stdin(if command.said.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        });
        if let Some(cwd) = &command.cwd {
            child.current_dir(cwd);
        }
        if let Some(env) = &command.env {
            child.env_clear().envs(&env.0);
        }
        if command.guest.is_some() {
            child.process_group(0);
        }
        if let Some(held) = &command.held {
            let mapping = FdMapping {
                parent_fd: held.0.try_clone_to_owned()?,
                child_fd: held.0.as_raw_fd(),
            };
            child.fd_mappings(vec![mapping]).map_err(io::Error::other)?;
        }
        child.start_alone()
    }

    /// Tells the child to end, with its `group` where it leads one, and kills it once the grace passed.
    fn end(&self, child: &mut Child, exited: &Exited, group: bool) {
        // The pid is still the child's, since nothing has reaped it; a kill that fails finds it gone.
        let pid = RawPid::from_child(child);
        match group {
            true => kill_process_group(pid, Signal::TERM).ok(),
            false => kill_process(pid, Signal::TERM).ok(),
        };
        if exited.exit_within(self.grace).is_none() {
            // The child is unreaped, so the pid is still its own; kill fails only once it exited.
            drop(child.kill());
        }
        if group {
            child.kill_group();
        }
    }
}

/// A watch on a child's exit that leaves the child unreaped, so its pid stays its own until its parent waits on it.
pub struct Exited(mpsc::Receiver<io::Result<()>>);

impl Exited {
    /// Watches `child`'s exit without reaping it.
    pub fn watch(child: &Child) -> Exited {
        let pid = RawPid::from_child(child);
        Exited(System::beside(move || Exited::unreaped(pid)))
    }

    /// Waits until `pid` exits, leaving it for `Child::wait` to reap.
    fn unreaped(pid: RawPid) -> io::Result<()> {
        loop {
            match waitid(
                WaitId::Pid(pid),
                WaitIdOptions::EXITED | WaitIdOptions::NOWAIT,
            ) {
                Ok(_) => return Ok(()),
                Err(Errno::INTR) => continue,
                Err(e) => return Err(e.into()),
            }
        }
    }

    /// The child's exit when it comes within `time`, else the watch, to wait on or to end the child by. The exit is
    /// answered once: the watch is spent on it.
    pub fn within(self, time: Duration) -> Result<io::Result<()>, Exited> {
        match self.exit_within(time) {
            Some(ended) => Ok(ended),
            None => Err(self),
        }
    }

    /// The exit, when it comes within `time`.
    fn exit_within(&self, time: Duration) -> Option<io::Result<()>> {
        self.0.recv_timeout(time).ok()
    }
}

/// An output pipe of a child.
trait Pipe: Read + Send + Sized + 'static {
    /// Reads the pipe to its end and keeps its first `longest` bytes; a read error ends the output where it stopped.
    fn drain(mut self, longest: u64) -> impl FnOnce() -> Vec<u8> + Send + 'static {
        move || {
            let mut out = Vec::new();
            drop(self.by_ref().take(longest).read_to_end(&mut out));
            // The rest is read away: a pipe closed on it would end the child halfway.
            drop(io::copy(&mut self, &mut io::sink()));
            out
        }
    }
}
impl Pipe for ChildStdout {}
impl Pipe for ChildStderr {}

/// Work on its own thread, so a child filling one pipe never blocks on another. Its answer is awaited up to a
/// deadline; a thread given up on ends once its pipe closes.
struct Background<T>(Option<mpsc::Receiver<T>>);

impl<T: Send + 'static> Background<T> {
    fn start(work: Option<impl FnOnce() -> T + Send + 'static>) -> Background<T> {
        Background(work.map(System::beside))
    }

    /// The answer by `until`: `Some(None)` with no work, `None` past the deadline.
    fn within(self, until: Instant) -> Option<Option<T>> {
        match self.0 {
            None => Some(None),
            Some(answer) => answer
                .recv_timeout(until.saturating_duration_since(Instant::now()))
                .ok()
                .map(Some),
        }
    }
}
