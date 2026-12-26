//! The fence of macOS around the programs that fetch and compile code of other people: cargo from a toolchain of this
//! machine, over a copy of the code, with nothing of this user's in reach.
//!
//! The system refuses what the fence does not name, to each program inside and to all they start. A watch beside them ends
//! them all where they pass a bound. They are found by the service that their fence alone lets them look up, so one that
//! left its group or its parent is found too.

use crate::compiled::Uncompiled;
use co_core::{
    Command,
    CommandRunner,
    Done,
    Env,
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
    ffi::CString,
    fmt::Write as _,
    fs,
    hash::{
        DefaultHasher,
        Hash as _,
        Hasher as _,
    },
    io,
    iter,
    path::{
        Path,
        PathBuf,
    },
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

/// How often the watch looks.
const LOOK: Duration = Duration::from_secs(1);
/// How many looks go by from one count of the folder to the next, which reads all of it.
const LOOKS_A_COUNT: u32 = 5;
/// How long the ended processes have to go.
const GONE: Duration = Duration::from_secs(10);
/// How long to wait before looking again whether they went: the system announces none that is another's child.
const AGAIN: Duration = Duration::from_millis(20);
/// How long a program of the system may take to answer.
const ASK: Duration = Duration::from_secs(60);
/// The most that is kept of what a fenced program writes to each of its outputs.
const OUTPUT: u64 = 256 * 1024 * 1024;
/// Limits itself, then becomes the program: `$0` is the most processes of this user, `$1` the seconds that a processor may
/// work for one of them. So one that lost its watch ends too.
const LIMITED: &str = r#"ulimit -u "$0" && ulimit -t "$1" && shift && exec "$@""#;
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
/// What else is read of the system: which compiler is chosen, and the certificates it trusts.
const CHOSEN: [&str; 3] = [
    "/private/var/select",
    "/private/var/db/xcode_select_link",
    "/private/etc/ssl",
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
/// IPv6, so nothing goes by IPv6. The two services look up a machine's name and judge its certificate.
const OUTSIDE: &str = r#"(allow network-outbound (remote tcp4 "*:443"))
(deny network-outbound (remote ip "localhost:*"))
(allow network-outbound (literal "/private/var/run/mDNSResponder"))
(allow mach-lookup (global-name "com.apple.trustd") (global-name "com.apple.trustd.agent"))
"#;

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
    /// A folder was not made.
    #[error("{}: {source}", path.display())]
    Io {
        /// Which.
        path: PathBuf,
        /// Why.
        source: io::Error,
    },
}

/// The compiler and cargo of one toolchain of this machine.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Toolchain(PathBuf);

impl Toolchain {
    /// The one that is installed for the version `named`; the machine's default where none is, or none is named. It is
    /// asked for in `folder`, which holds nothing of the project's.
    pub(crate) fn of(
        named: Option<&str>,
        folder: &Path,
        runner: &dyn CommandRunner,
    ) -> Result<Toolchain, RunError> {
        let named =
            named.and_then(|named| Toolchain::asked(Some(named), folder, runner).ok());
        match named.filter(|found| found.program("cargo").is_file()) {
            Some(found) => Ok(found),
            None => Toolchain::asked(None, folder, runner),
        }
    }

    fn asked(
        named: Option<&str>,
        folder: &Path,
        runner: &dyn CommandRunner,
    ) -> Result<Toolchain, RunError> {
        let mut env = Env::current();
        // Rustup would fetch a toolchain that is not there.
        env.0.insert("RUSTUP_AUTO_INSTALL".into(), "0".into());
        if let Some(named) = named {
            env.0.insert("RUSTUP_TOOLCHAIN".into(), named.into());
        }
        let words = ["rustc", "--print", "sysroot"].map(str::to_owned);
        let asked = Command::new(words, ASK).cwd(folder).env(env);
        let told = runner.run(&asked)?.checked()?.stdout;
        let folder = PathBuf::from(String::from_utf8_lossy(&told).trim());
        // The sandbox knows a program by its path without links.
        Ok(Toolchain(folder.canonicalize().unwrap_or(folder)))
    }

    fn program(&self, name: &str) -> PathBuf {
        self.0.join("bin").join(name)
    }
}

/// What a fenced program does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    /// Gets the packages from other machines. No program but the toolchain's starts.
    Fetch,
    /// Compiles, and so runs what the project says, without a network.
    Compile,
}

impl Step {
    /// What is said of one that failed, in the form in which cargo tells an error. The project's own code writes what cargo
    /// says, so none of that is told.
    fn failed(self) -> &'static str {
        match self {
            Step::Fetch => {
                "error: a package of it is not to be had: only what everybody may fetch by https is"
            }
            Step::Compile => "error: the code does not compile here, without a network",
        }
    }
}

/// The folders of one build. Each lies in the build's own folder, by its path without links.
#[derive(Clone, Debug)]
struct Folders {
    /// The checkout.
    code: PathBuf,
    /// The lock file that the fetch writes there, where the project has none.
    lock: Option<PathBuf>,
    /// The packages that cargo fetched for this build alone.
    store: PathBuf,
    /// For what is written for a moment: the programs' home too.
    moment: PathBuf,
    /// What a build writes.
    built: [PathBuf; 2],
}

/// The fence around the programs of one build.
#[derive(Clone, Debug)]
pub(crate) struct Fence {
    folders: Folders,
    toolchain: Toolchain,
    /// The program that cargo starts in the compiler's place.
    program: PathBuf,
    inside: Inside,
}

/// The build that a fence goes around.
pub(crate) struct Fenced<'b> {
    /// Its own folder, by the path without links.
    pub(crate) folder: &'b Path,
    /// The checkout.
    pub(crate) code: &'b Path,
    /// The lock file that the fetch writes there, where the project has none.
    pub(crate) lock: Option<PathBuf>,
    /// What the compiling writes to, in that folder.
    pub(crate) built: [PathBuf; 2],
    /// The program that cargo starts in the compiler's place.
    pub(crate) program: &'b Path,
    /// What compiles.
    pub(crate) toolchain: Toolchain,
    /// How much it may take.
    pub(crate) bounds: Bounds,
    /// When it began.
    pub(crate) began: Instant,
}

impl Fenced<'_> {
    /// Its fence, in which nothing runs yet: what an earlier build of this folder left is ended.
    pub(crate) fn fence(self, runner: &dyn CommandRunner) -> Result<Fence, FenceError> {
        let inside = Inside::of(self.folder, self.bounds, self.began);
        inside.end().map_err(FenceError::Remain)?;
        let folders = Folders {
            code: self.code.canonicalize().map_err(io_at(self.code))?,
            lock: self.lock,
            store: self.folder.join("store"),
            moment: self.folder.join("moment"),
            built: self.built,
        };
        if folders.moment.exists() {
            fs::remove_dir_all(&folders.moment).map_err(io_at(&folders.moment))?;
        }
        for folder in [&folders.store, &folders.moment]
            .into_iter()
            .chain(&folders.built)
        {
            fs::create_dir_all(folder).map_err(io_at(folder))?;
        }
        let program = self.program.canonicalize().map_err(io_at(self.program))?;
        let fence = Fence {
            folders,
            toolchain: self.toolchain,
            program,
            inside,
        };
        let version = Command::new(["cargo", "--version"].map(str::to_owned), ASK)
            .cwd(self.folder)
            .env(fence.env());
        let starts = fence.command(&version, Step::Compile)?;
        match runner.run(&starts) {
            Ok(done) if done.succeeded() => Ok(fence),
            Ok(done) => Err(FenceError::NoSandbox(done.said())),
            Err(error) => Err(FenceError::NoSandbox(error.to_string())),
        }
    }
}

impl Fence {
    /// The environment of a fenced program: nothing of this process's own.
    pub(crate) fn env(&self) -> Env {
        let mut path = self.toolchain.0.join("bin").into_os_string();
        path.push(":/usr/bin:/bin:/usr/sbin:/sbin");
        let moment = self.folders.moment.as_os_str();
        let set = [
            ("PATH", path),
            ("HOME", moment.into()),
            ("TMPDIR", moment.into()),
            ("CARGO_HOME", self.folders.store.clone().into()),
            ("RUSTC", self.toolchain.program("rustc").into()),
            ("RUSTDOC", self.toolchain.program("rustdoc").into()),
        ];
        Env(set
            .into_iter()
            .map(|(name, value)| (name.into(), value))
            .collect())
    }

    /// What runs a command of `step` in the fence: cargo or rustc by its bare name, which is the toolchain's.
    pub(crate) fn step<'f>(
        &'f self,
        step: Step,
        runner: &'f dyn CommandRunner,
    ) -> Runs<'f> {
        Runs {
            fence: self,
            step,
            runner,
        }
    }

    /// `command` as it starts in the fence.
    fn command<'l>(
        &self,
        command: &Command<'l>,
        step: Step,
    ) -> Result<Command<'l>, FenceError> {
        let mut words = command.argv().iter();
        let program = words.next().map_or("", String::as_str);
        let program = text(&self.toolchain.program(program))?.to_owned();
        let running = Process::of_user().map_or(0, |all| all.len());
        let most = running + self.inside.bounds.processes as usize;
        let lead = [
            "/bin/bash",
            "-c",
            LIMITED,
            &most.to_string(),
            &self.inside.bounds.time.as_secs().max(1).to_string(),
            SANDBOX,
            "-p",
            &self.profile(step)?,
        ]
        .map(str::to_owned);
        let argv = lead.into_iter().chain([program]).chain(words.cloned());
        Ok(command.clone().with_argv(argv).guest(OUTPUT))
    }

    /// The rules of the fence for `step`.
    fn profile(&self, step: Step) -> Result<String, FenceError> {
        let Folders {
            code,
            store,
            moment,
            built,
            ..
        } = &self.folders;
        let toolchain = &self.toolchain.0;
        let mut rules = BEGINS.to_owned();
        let system = SYSTEM.iter().chain(&CHOSEN).map(Path::new);
        let own = [toolchain, code, store, moment].map(PathBuf::as_path);
        let (starts, writes): (Vec<&Path>, Vec<&Path>) = match step {
            Step::Fetch => (vec![toolchain], vec![store, moment]),
            Step::Compile => (
                SYSTEM
                    .iter()
                    .map(Path::new)
                    .chain(own)
                    .chain([self.program.as_path()])
                    .chain(built.iter().map(PathBuf::as_path))
                    .collect(),
                iter::once(moment)
                    .chain(built)
                    .map(PathBuf::as_path)
                    .collect(),
            ),
        };
        let reads: Vec<&Path> = system.chain(own).chain(starts.iter().copied()).collect();
        let above: BTreeSet<&Path> = reads
            .iter()
            .flat_map(|path| path.ancestors().skip(1))
            .collect();
        rules.allow("file-read*", "subpath", &reads)?;
        rules.allow("file-read-metadata", "literal", above)?;
        rules.allow("process-exec* file-map-executable", "subpath", &starts)?;
        if step == Step::Compile {
            // Apple's compiler, where it came with Xcode, by whatever version stands in the name.
            rules.push_str(
                "(allow file-read* process-exec* file-map-executable (regex #\"^/Applications/Xcode[^/]*[.]app(/|$)\"))\n",
            );
        }
        if let (Step::Fetch, Some(lock)) = (step, &self.folders.lock) {
            rules.allow("file-write*", "literal", [lock])?;
        }
        rules.allow("file-write*", "subpath", &writes)?;
        // Else a link could take the place of the folder itself, and lead who reads it later elsewhere.
        rules.deny("file-write*", "literal", &writes)?;
        if step == Step::Fetch {
            rules.push_str(OUTSIDE);
        }
        let mark = self.inside.mark.to_string_lossy();
        rules.allow("mach-lookup", "global-name", [Path::new(mark.as_ref())])?;
        Ok(rules)
    }
}

/// What runs the commands of one step in a fence.
pub(crate) struct Runs<'f> {
    fence: &'f Fence,
    step: Step,
    runner: &'f dyn CommandRunner,
}

impl Runs<'_> {
    /// What is told of a failure where cargo `said` something, a line each: our own words, then the crates that did not
    /// compile, by names that a package can have.
    fn failed(&self, said: &str) -> String {
        let uncompiled = said
            .lines()
            .filter_map(Uncompiled::of)
            .filter(Uncompiled::is_named);
        let uncompiled = uncompiled.map(|one| one.to_string());
        let lines = [self.step.failed().to_owned()]
            .into_iter()
            .chain(uncompiled);
        lines.collect::<Vec<_>>().join("\n")
    }
}

impl CommandRunner for Runs<'_> {
    fn run(&self, command: &Command) -> Result<Done, RunError> {
        let program = command.argv().first().cloned().unwrap_or_default();
        let unstarted = |source: io::Error| RunError::Spawn {
            program: program.clone(),
            source,
        };
        let fenced = self
            .fence
            .command(command, self.step)
            .map_err(|error| unstarted(io::Error::other(error)))?;
        let inside = &self.fence.inside;
        let (done, passed) = thread::scope(|scope| {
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
        let failed = |why: String| RunError::Failed {
            program: program.clone(),
            code: None,
            stderr: format!("error: {why}"),
        };
        match passed {
            Ok(None) => {}
            Ok(Some(bound)) => return Err(failed(bound)),
            Err(_) => return Err(failed("nothing watched over it".to_owned())),
        }
        let done = done?;
        Ok(Done {
            stderr: match done.succeeded() {
                true => Vec::new(),
                false => self.failed(&done.said()).into(),
            },
            program,
            ..done
        })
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

    /// Waits until the program `ended`, and ends all that runs inside once it passes a bound: says which.
    fn watch(&self, ended: &Receiver<()>) -> Option<String> {
        for look in 0_u32.. {
            if ended.recv_timeout(LOOK) != Err(RecvTimeoutError::Timeout) {
                break;
            }
            if let Some(bound) = self.passed(look) {
                // What still runs is ended once more after the program, and told there.
                self.end().ok();
                return Some(bound);
            }
        }
        None
    }

    /// The bound that they pass; one that cannot be read is passed.
    fn passed(&self, look: u32) -> Option<String> {
        let Bounds {
            time,
            memory,
            processes,
            folder,
        } = self.bounds;
        if Instant::now() >= self.until {
            return Some(format!("it took longer than {time:?}"));
        }
        let Ok(running) = self.running() else {
            return Some("its processes could not be counted".to_owned());
        };
        if running.len() > processes as usize {
            return Some(format!("it ran more than {processes} processes at once"));
        }
        let held: u64 = running.iter().filter_map(|process| process.memory()).sum();
        if held > memory.0 {
            return Some(format!("it took more than {memory} of memory"));
        }
        if look % LOOKS_A_COUNT > 0 {
            return None;
        }
        match Size::of(&[self.folder.clone()]) {
            Ok(bytes) if bytes <= folder.0 => None,
            Ok(_) => Some(format!("it wrote more than {folder}")),
            Err(_) => Some("what it wrote could not be counted".to_owned()),
        }
    }

    /// Ends all that runs inside, and waits until it is gone. Each is stopped before any is ended: one that runs on could
    /// start another meanwhile.
    fn end(&self) -> io::Result<()> {
        let until = Instant::now() + GONE;
        loop {
            let mut stopped = BTreeSet::new();
            loop {
                let mut running = self.running()?;
                running.retain(|process| stopped.insert(process.0));
                if running.is_empty() {
                    break;
                }
                for process in running {
                    process.send(Signal::STOP);
                }
            }
            if stopped.is_empty() {
                return Ok(());
            }
            if Instant::now() >= until {
                return Err(io::Error::other(format!("{} still run", stopped.len())));
            }
            for pid in stopped {
                Process(pid).send(Signal::KILL);
            }
            thread::sleep(AGAIN);
        }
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
