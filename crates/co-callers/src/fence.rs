//! The fence around the programs that read, fetch and compile code of other people, with nothing of this user's in reach: the
//! sandbox of macOS, or one that whoever started this program put around it.
//!
//! The system refuses what the fence does not name, to each program inside and to all they start. A watch beside them ends
//! them all where they pass a bound. They are found by the service that their fence alone lets them look up, so one that
//! left its group or its parent is found too.

use co_core::{
    Command,
    CommandRunner,
    Done,
    Env,
    Refuses,
    RunError,
    SANDBOX,
};
use co_sys::{
    Bytes,
    Process,
    Size,
};
use rustix::process::{
    Pid,
    Signal,
    kill_process,
};
use std::{
    collections::BTreeSet,
    ffi::{
        CString,
        OsStr,
    },
    fmt::Write as _,
    fs,
    hash::{
        DefaultHasher,
        Hash as _,
        Hasher as _,
    },
    io,
    num::NonZero,
    path::{
        Path,
        PathBuf,
    },
    slice,
    sync::mpsc::{
        self,
        Receiver,
        RecvTimeoutError,
    },
    thread,
    time::{
        Duration,
        Instant,
    },
};

/// The ending of the file that stops a build: it stands beside the build's folder and has its name.
pub const STOP: &str = "stop";
/// How often the watch looks.
const LOOK: Duration = Duration::from_secs(1);
/// How many looks go by from one count of the folder to the next, which reads all of it.
const LOOKS_A_COUNT: u32 = 5;
/// How long the ended processes have to go.
const GONE: Duration = Duration::from_secs(10);
/// How long to wait before looking again whether they went.
const AGAIN: Duration = Duration::from_millis(20);
/// How long a program of the system may take to answer.
const ASK: Duration = Duration::from_secs(60);
/// The most that is kept of what a fenced program writes to each of its outputs.
const OUTPUT: u64 = 256 * 1024 * 1024;
/// How much longer than the build each processor may work for one of its programs: the watch ends one that computes on all
/// of them first, and says why.
const SPARE: Duration = Duration::from_secs(60);
/// Limits itself, then becomes the program: `$0` is the most processes of this user, `$1` the seconds that the
/// processors may work for one of them, all its threads together. So one that lost its watch ends too.
const LIMITED: &str = r#"ulimit -u "$0" && ulimit -t "$1" && shift && exec "$@""#;
/// The same of the seconds alone, which are `$0`, where another fence counts the processes.
const TIMED: &str = r#"ulimit -t "$0" && exec "$@""#;
/// The variables that each fenced program gets: where programs lie, its home, and where it writes for a moment.
pub(crate) const VARIABLES: [&str; 3] = ["PATH", "HOME", "TMPDIR"];
/// The folders of the system and of Apple's compiler: they hold programs, and nothing of a user's.
const SYSTEM: [&str; 9] = [
    "/System",
    "/usr/bin",
    "/usr/lib",
    "/usr/libexec",
    "/usr/share",
    "/bin",
    "/sbin",
    "/Library/Apple",
    "/Library/Developer",
];
/// What else is read of the system: which compiler is chosen and that its licence is accepted, without which Apple's `make`
/// does not start; the certificates it trusts; and the libraries that Homebrew installs, by which build scripts look for one
/// such as OpenSSL. None of its programs starts.
const CHOSEN: [&str; 6] = [
    "/private/var/select",
    "/private/var/db/xcode_select_link",
    "/Library/Preferences/com.apple.dt.Xcode.plist",
    "/private/etc/ssl",
    "/opt/homebrew/Cellar",
    "/opt/homebrew/opt",
];
/// What every fence begins with. The system's own rules let a program start; all they allow of writing, of the network and
/// of other processes' services is taken back.
const BEGINS: &str = r#"(version 1)
(deny default)
(import "system.sb")
(deny file-write* network* mach-lookup mach-register)
(allow file-write-data (literal "/dev/null") (literal "/dev/zero") (subpath "/dev/fd"))
(allow process-fork)
(allow signal process-info* (target same-sandbox))
(allow file-read-metadata (literal "/usr") (literal "/private") (literal "/Library") (literal "/Applications"))
(allow mach-lookup (global-name "com.apple.system.opendirectoryd.libinfo"))
"#;
/// The way to other machines, by https alone. `localhost` is each address of this machine but for an IPv4 one written as
/// IPv6, so nothing goes by IPv6. The services look up a machine's name and judge its certificate, `SecurityServer` for the
/// git inside cargo. That one opens a keychain too, whose file the fence lets nobody read.
const OUTSIDE: &str = r#"(allow network-outbound (remote tcp4 "*:443"))
(deny network-outbound (remote ip "localhost:*"))
(allow network-outbound (literal "/private/var/run/mDNSResponder"))
(allow mach-lookup (global-name "com.apple.trustd") (global-name "com.apple.trustd.agent") (global-name "com.apple.SecurityServer"))
"#;

/// Apple's compiler where it came with Xcode, by whatever version stands in the name.
const XCODE: &str = "(allow file-read* process-exec* file-map-executable (regex #\"^/Applications/Xcode[^/]*[.]app(/|$)\"))\n";

/// How much the fenced programs of one build may take together.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bounds {
    /// The time, from its first step on.
    pub time: Duration,
    /// The memory.
    pub memory: Bytes,
    /// How many processes run at once.
    pub processes: u32,
    /// The folder of the build, with all that was fetched.
    pub folder: Bytes,
}

impl Default for Bounds {
    fn default() -> Bounds {
        Bounds {
            time: Duration::from_secs(30 * 60),
            memory: Bytes(8 * Bytes::GB),
            processes: 256,
            folder: Bytes(12 * Bytes::GB),
        }
    }
}

/// Who keeps the programs of a build from the rest of the machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Wall {
    /// This program, by the sandbox of macOS, which no other system has.
    Own,
    /// Whoever started this program, which stands in a fence itself: that bounds the memory and the processes too.
    Callers,
}

/// Why a fence does not stand.
#[derive(Debug, thiserror::Error)]
pub enum FenceError {
    /// Only macOS has this sandbox, and it starts none inside another.
    #[error(
        "the system starts no sandbox here, and code of other people compiles in one alone: {0}"
    )]
    NoSandbox(String),
    /// A path that no rule can name.
    #[error("{}: its name is no text", .0.display())]
    NoText(PathBuf),
    /// Programs of an earlier build of this folder still run.
    #[error("programs of an earlier build do not end: {0}")]
    Remain(io::Error),
    /// The processes of this user were not listed, so no limit can be set on those of the build.
    #[error("the processes of this user could not be counted: {0}")]
    Uncounted(io::Error),
    /// A folder was not made.
    #[error("{}: {source}", path.display())]
    Io {
        /// Which.
        path: PathBuf,
        /// Why.
        source: io::Error,
    },
}

impl Refuses for FenceError {}

/// What the programs of one command may do in a fence, beyond what it allows each.
#[derive(Clone, Debug, Default)]
pub(crate) struct May {
    /// The folders and files whose programs start, and which are read.
    pub(crate) starts: Vec<PathBuf>,
    /// The folders that are read beside what every program of the fence reads.
    pub(crate) reads: Vec<PathBuf>,
    /// Whether those of the system and Apple's compiler start too.
    pub(crate) system: bool,
    /// The folders below which they write.
    pub(crate) writes: Vec<PathBuf>,
    /// Whether they reach other machines, by https alone.
    pub(crate) outside: bool,
}

/// The fence around the programs of one build.
#[derive(Clone, Debug)]
pub(crate) struct Fence {
    /// What each of them reads.
    reads: Vec<PathBuf>,
    /// For what is written for a moment, which each may: the programs' home too.
    moment: PathBuf,
    wall: Wall,
    inside: Inside,
}

impl Fence {
    /// The fence of the build whose own folder is `folder` and that `began` then: its programs read `reads` too. Each path
    /// is the one without links. Nothing runs in it yet, and what an earlier build of this folder left is ended.
    pub(crate) fn around(
        folder: &Path,
        reads: Vec<PathBuf>,
        (wall, bounds, began): (Wall, Bounds, Instant),
        runner: &dyn CommandRunner,
    ) -> Result<Fence, FenceError> {
        let inside = Inside::of(folder, bounds, began);
        inside.end().map_err(FenceError::Remain)?;
        let moment = folder.join("moment");
        if moment.exists() {
            fs::remove_dir_all(&moment).map_err(io_at(&moment))?;
        }
        fs::create_dir_all(&moment).map_err(io_at(&moment))?;
        let fence = Fence {
            reads,
            moment,
            wall,
            inside,
        };
        if wall == Wall::Callers {
            return Ok(fence);
        }
        let nothing = Command::new(["/usr/bin/true".to_owned()], ASK)
            .cwd(folder)
            .env(fence.env(&[]));
        let system = May {
            system: true,
            ..May::default()
        };
        match runner.run(&fence.command(&nothing, &system)?) {
            Ok(done) if done.succeeded() => Ok(fence),
            Ok(done) => Err(FenceError::NoSandbox(done.said())),
            Err(error) => Err(FenceError::NoSandbox(error.to_string())),
        }
    }

    /// Whether the time of the build is up, for the work between its programs.
    pub(crate) fn is_over(&self) -> bool {
        Instant::now() >= self.inside.until
    }

    /// Where the programs write for a moment.
    pub(crate) fn moment(&self) -> &Path {
        &self.moment
    }

    /// The environment of a fenced program, which finds others in `folders` first: nothing of this process's own.
    pub(crate) fn env(&self, folders: &[&Path]) -> Env {
        let system = ["/usr/bin", "/bin", "/usr/sbin", "/sbin"].map(Path::new);
        let path: Vec<&OsStr> = folders
            .iter()
            .chain(&system)
            .map(|folder| folder.as_os_str())
            .collect();
        let moment = self.moment.as_os_str();
        let set = [path.join(OsStr::new(":")), moment.into(), moment.into()];
        Env(VARIABLES
            .into_iter()
            .zip(set)
            .map(|(name, value)| (name.into(), value))
            .collect())
    }

    /// What runs commands here that do what they `may`. Each names its program by the path without links.
    pub(crate) fn lets<'f>(
        &'f self,
        may: May,
        runner: &'f dyn CommandRunner,
    ) -> Runs<'f> {
        Runs {
            fence: self,
            may,
            runner,
        }
    }

    /// `command` as it starts in the fence.
    fn command<'l>(
        &self,
        command: &Command<'l>,
        may: &May,
    ) -> Result<Command<'l>, FenceError> {
        let processors = thread::available_parallelism().map_or(1, NonZero::get);
        let seconds = (self.inside.bounds.time + SPARE).as_secs() * processors as u64;
        let led = |lead: &[&str]| {
            let lead = lead.iter().map(|word| (*word).to_owned());
            let argv = lead.chain(command.argv().iter().cloned());
            command.clone().with_argv(argv).guest(OUTPUT)
        };
        if self.wall == Wall::Callers {
            return Ok(led(&["/bin/bash", "-c", TIMED, &seconds.to_string()]));
        }
        // The limit counts all processes of this user: one without those that run already lets nothing start.
        let running = Process::of_user().map_err(FenceError::Uncounted)?.len();
        let most = running + self.inside.bounds.processes as usize;
        Ok(led(&[
            "/bin/bash",
            "-c",
            LIMITED,
            &most.to_string(),
            &seconds.to_string(),
            SANDBOX,
            "-p",
            &self.profile(may)?,
        ]))
    }

    /// The rules for programs that do what they `may`.
    fn profile(&self, may: &May) -> Result<String, FenceError> {
        let mut rules = BEGINS.to_owned();
        let system = SYSTEM.iter().map(Path::new);
        let starts: Vec<&Path> = may
            .starts
            .iter()
            .map(PathBuf::as_path)
            .chain(system.clone().filter(|_| may.system))
            .collect();
        let writes: Vec<&Path> = may
            .writes
            .iter()
            .chain([&self.moment])
            .map(PathBuf::as_path)
            .collect();
        let reads: Vec<&Path> = system
            .chain(CHOSEN.iter().map(Path::new))
            .chain(self.reads.iter().chain(&may.reads).map(PathBuf::as_path))
            .chain(starts.iter().copied())
            .chain(writes.iter().copied())
            .collect();
        let above: BTreeSet<&Path> = reads
            .iter()
            .flat_map(|path| path.ancestors().skip(1))
            .collect();
        rules.allow("file-read*", "subpath", &reads)?;
        rules.allow("file-read-metadata", "literal", above)?;
        if !starts.is_empty() {
            rules.allow("process-exec* file-map-executable", "subpath", &starts)?;
        }
        if may.system {
            rules.push_str(XCODE);
        }
        rules.allow("file-write*", "subpath", &writes)?;
        // Else a link could take the place of the folder itself, and lead who reads it later elsewhere.
        rules.deny("file-write*", "literal", &writes)?;
        // Else a script could lock a file so that nobody removes it.
        rules.push_str("(deny file-write-flags file-write-acl)\n");
        if may.outside {
            rules.push_str(OUTSIDE);
        }
        let mark = self.inside.mark.to_string_lossy();
        rules.allow("mach-lookup", "global-name", [Path::new(mark.as_ref())])?;
        Ok(rules)
    }
}

/// What runs commands in a fence.
pub(crate) struct Runs<'f> {
    fence: &'f Fence,
    may: May,
    runner: &'f dyn CommandRunner,
}

impl CommandRunner for Runs<'_> {
    fn run(&self, command: &Command) -> Result<Done, RunError> {
        let program = command.argv().first().cloned().unwrap_or_default();
        let fenced =
            self.fence
                .command(command, &self.may)
                .map_err(|error| RunError::Spawn {
                    program: program.clone(),
                    source: io::Error::other(error),
                })?;
        let inside = &self.fence.inside;
        let began = Instant::now();
        let (done, watched) = thread::scope(|scope| {
            let (ran, ended) = mpsc::channel::<()>();
            let watch = scope.spawn(move || inside.watch(&ended));
            let done = self.runner.run(&fenced);
            drop(ran);
            (done, watch.join())
        });
        inside.end().map_err(|source| RunError::Wait {
            program: program.clone(),
            source,
        })?;
        let ended = |why: String| RunError::Failed {
            program: program.clone(),
            code: None,
            stderr: format!("error: {why}"),
        };
        let Ok(Watched { passed, most }) = watched else {
            return Err(ended("nothing watched over it".to_owned()));
        };
        let step = command.argv().get(1);
        tracing::info!(%program, step, took = ?began.elapsed(), memory = %most, "a fenced step ended");
        match passed {
            Some(Passed::Always(why)) => Err(RunError::PastBound(why)),
            Some(Passed::Now(why)) => Err(ended(why)),
            None => Ok(Done { program, ..done? }),
        }
    }
}

/// Why the watch ended the programs of a command.
#[derive(Clone, Debug)]
enum Passed {
    /// They took more than they may, and would the next time.
    Always(String),
    /// The next time may go otherwise: a busy machine is enough for a time that is over.
    Now(String),
}

/// What the watch over one command saw.
#[derive(Clone, Debug)]
struct Watched {
    /// Why it ended the programs.
    passed: Option<Passed>,
    /// The most memory that they held at one look.
    most: Bytes,
}

/// What a build in this folder, by its path without links, left running when its watch was itself ended.
#[derive(Clone, Copy, Debug)]
pub struct LeftIn<'f>(pub &'f Path);

impl LeftIn<'_> {
    /// Ends it, and waits until it is gone.
    pub fn end(self) -> Result<(), FenceError> {
        let inside = Inside::of(self.0, Bounds::default(), Instant::now());
        inside.end().map_err(FenceError::Remain)
    }
}

/// The processes inside one build's fences.
#[derive(Clone, Debug)]
struct Inside {
    /// The service that a program inside may look up, and none outside a fence is refused. Nobody offers it.
    mark: CString,
    /// One that a program inside may not look up, as any but its own.
    other: CString,
    bounds: Bounds,
    folder: PathBuf,
    /// A file that ends them once it is there. It stands beside the folder, where nothing inside may write.
    stop: PathBuf,
    /// When the time is over.
    until: Instant,
}

impl Inside {
    fn of(folder: &Path, bounds: Bounds, began: Instant) -> Inside {
        // By the folder, so that the next build there finds what one left whose watch was itself ended.
        let mut hash = DefaultHasher::new();
        folder.hash(&mut hash);
        let mark = format!("co.fence.{:016x}", hash.finish());
        Inside {
            other: CString::new(format!("{mark}.other")).unwrap_or_default(),
            mark: CString::new(mark).unwrap_or_default(),
            bounds,
            stop: folder.with_extension(STOP),
            folder: folder.to_owned(),
            until: began + bounds.time,
        }
    }

    /// Those that run now.
    fn running(&self) -> io::Result<Vec<Process>> {
        let mut all = Process::of_user()?;
        all.retain(|process| {
            process.may_look_up(&self.other) == Some(false)
                && process.may_look_up(&self.mark) == Some(true)
        });
        Ok(all)
    }

    /// Waits until the program `ended`, and ends all that runs inside once it passes a bound.
    fn watch(&self, ended: &Receiver<()>) -> Watched {
        let mut most = Bytes(0);
        for look in 0_u32.. {
            if ended.recv_timeout(LOOK) != Err(RecvTimeoutError::Timeout) {
                break;
            }
            if let Some(bound) = self.passed(look, &mut most) {
                self.end_until(ended);
                return Watched {
                    passed: Some(bound),
                    most,
                };
            }
        }
        Watched { passed: None, most }
    }

    /// Ends all that runs inside, again after each look, until the program `ended`: one try can fail, or miss some.
    fn end_until(&self, ended: &Receiver<()>) {
        loop {
            if let Err(error) = self.end() {
                tracing::warn!(%error, "what runs in the fence did not end yet");
            }
            if ended.recv_timeout(LOOK) != Err(RecvTimeoutError::Timeout) {
                return;
            }
        }
    }

    /// Why they are to end: they pass a bound, or one cannot be read. `most` grows to the memory that they hold.
    fn passed(&self, look: u32, most: &mut Bytes) -> Option<Passed> {
        let Bounds {
            time,
            memory,
            processes,
            folder,
        } = self.bounds;
        if self.stop.exists() {
            return Some(Passed::Now("it was stopped".to_owned()));
        }
        if Instant::now() >= self.until {
            return Some(Passed::Now(format!("it took longer than {time:?}")));
        }
        let Ok(running) = self.running() else {
            let why = "its processes could not be counted";
            return Some(Passed::Now(why.to_owned()));
        };
        if running.len() > processes as usize {
            let why = format!("it ran more than {processes} processes at once");
            return Some(Passed::Always(why));
        }
        let held: u64 = running.iter().filter_map(|process| process.memory()).sum();
        *most = (*most).max(Bytes(held));
        if held > memory.0 {
            let why = format!("it took more than {memory} of memory");
            return Some(Passed::Always(why));
        }
        if !look.is_multiple_of(LOOKS_A_COUNT) {
            return None;
        }
        match Size::of(slice::from_ref(&self.folder)) {
            Ok(bytes) if bytes <= folder.0 => None,
            Ok(_) => Some(Passed::Always(format!("it wrote more than {folder}"))),
            Err(_) => Some(Passed::Now("what it wrote could not be counted".to_owned())),
        }
    }

    /// Ends all that runs inside, and waits until it is gone. A list of processes that does not read is asked for again.
    #[expect(
        clippy::disallowed_methods,
        reason = "the system announces the end of its own children alone"
    )]
    fn end(&self) -> io::Result<()> {
        let until = Instant::now() + GONE;
        loop {
            let left = match self.kill() {
                Ok(0) => return Ok(()),
                Ok(killed) => io::Error::other(format!("{killed} still run")),
                Err(error) => error,
            };
            if Instant::now() >= until {
                return Err(left);
            }
            thread::sleep(AGAIN);
        }
    }

    /// Kills all that runs inside, and answers how many those were. Each is stopped before any is killed: one that runs on
    /// could start another meanwhile. Where a list does not read, what was stopped by then is killed all the same.
    fn kill(&self) -> io::Result<usize> {
        let mut stopped = BTreeSet::new();
        let listed = loop {
            let mut running = match self.running() {
                Ok(running) => running,
                Err(error) => break Err(error),
            };
            running.retain(|process| stopped.insert(process.0));
            if running.is_empty() {
                break Ok(());
            }
            for process in running {
                process.send(Signal::STOP);
            }
        };
        for pid in &stopped {
            Process(*pid).send(Signal::KILL);
        }
        listed.map(|()| stopped.len())
    }
}

/// A process that is told to do something.
trait Told {
    /// Sends it `signal`; one that is gone needs none.
    fn send(self, signal: Signal);
}

impl Told for Process {
    fn send(self, signal: Signal) {
        if let Some(pid) = Pid::from_raw(self.0) {
            kill_process(pid, signal).ok();
        }
    }
}

/// The rules of a sandbox as they are written.
trait Rules {
    /// Adds the rule that `does` what stands before it to each of `paths`, by the filter `by`.
    fn rule<'p>(
        &mut self,
        does: &str,
        by: &str,
        paths: impl IntoIterator<Item = impl AsRef<Path> + 'p>,
    ) -> Result<(), FenceError>;

    /// Allows `operations` on each of `paths`.
    fn allow<'p>(
        &mut self,
        operations: &str,
        by: &str,
        paths: impl IntoIterator<Item = impl AsRef<Path> + 'p>,
    ) -> Result<(), FenceError> {
        self.rule(&format!("allow {operations}"), by, paths)
    }

    /// Denies `operations` on each of `paths`.
    fn deny<'p>(
        &mut self,
        operations: &str,
        by: &str,
        paths: impl IntoIterator<Item = impl AsRef<Path> + 'p>,
    ) -> Result<(), FenceError> {
        self.rule(&format!("deny {operations}"), by, paths)
    }
}

impl Rules for String {
    fn rule<'p>(
        &mut self,
        does: &str,
        by: &str,
        paths: impl IntoIterator<Item = impl AsRef<Path> + 'p>,
    ) -> Result<(), FenceError> {
        write!(self, "({does}").ok();
        for path in paths {
            let path = text(path.as_ref())?
                .replace('\\', "\\\\")
                .replace('"', "\\\"");
            write!(self, " ({by} \"{path}\")").ok();
        }
        self.push_str(")\n");
        Ok(())
    }
}

fn text(path: &Path) -> Result<&str, FenceError> {
    path.to_str()
        .ok_or_else(|| FenceError::NoText(path.to_owned()))
}

/// Of a path, the error that names it.
fn io_at(path: &Path) -> impl FnOnce(io::Error) -> FenceError + '_ {
    move |source| FenceError::Io {
        path: path.to_owned(),
        source,
    }
}
