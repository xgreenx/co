//! The part of a run that the machine does which builds for others: it takes the folder of the run's branch, brings the files
//! there from a pack, and starts the command in a fence. One connection carries all of it: the order and the files come in, and
//! the log goes out. The exit code tells how the run ended.

use std::{
    convert::Infallible,
    env,
    fs::{
        self,
        File,
        TryLockError,
    },
    io::{
        self,
        BufRead as _,
        BufReader,
        Read,
        Write as _,
    },
    os::{
        fd::OwnedFd,
        unix::process::CommandExt as _,
    },
    path::{
        Path,
        PathBuf,
    },
    process::Command,
    slice,
    sync::mpsc::{
        self,
        RecvTimeoutError,
    },
    thread,
    time::{
        Duration,
        Instant,
        SystemTime,
    },
};

use co_core::{
    CommandRunner,
    Home,
    IfThere as _,
    RunError,
    Sha,
    StartsAlone as _,
};
use rustix::process::getuid;

use crate::away::{
    Asks,
    BEGINS,
    Fate,
    HOLDS,
    NOTHING,
    Order,
    REFUSES,
    RunFolder,
    RunFolderError,
    TOOK,
    WAITS_ONE,
};

mod fence;
mod order;
mod place;
mod reading;
mod standing;

use fence::Fence;
use place::Place;
use standing::Standing;

/// The exit code of an order that never runs here.
const NEVER: u8 = 2;

/// Why an order did not run to an end of its own.
#[derive(Debug, thiserror::Error)]
pub enum ServerError {
    /// It never runs here, now or later.
    #[error("{0}")]
    Refused(String),
    /// Its caller left before the files came.
    #[error("the files did not come")]
    Left,
    /// A file or a folder.
    #[error("{}: {source}", path.display())]
    Io {
        /// It.
        path: PathBuf,
        /// What the system says.
        source: io::Error,
    },
    /// The connection to the caller.
    #[error("the caller is lost: {0}")]
    Caller(#[source] io::Error),
    /// The fence does not start.
    #[error("no fence for the command: {0}")]
    Fence(#[source] io::Error),
    /// The folder does not take the files.
    #[error(transparent)]
    Folder(#[from] RunFolderError),
    /// The copy of a folder.
    #[error(transparent)]
    Copy(#[from] RunError),
}

impl ServerError {
    fn at(path: &Path) -> impl FnOnce(io::Error) -> ServerError {
        let path = path.to_owned();
        move |source| ServerError::Io { path, source }
    }

    /// The exit code that tells the caller of it.
    fn code(&self) -> u8 {
        match self {
            ServerError::Refused(_) => NEVER,
            _ => Fate::Lost.into(),
        }
    }
}

/// A machine that builds for others, as its user of the runs sees it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Server {
    /// The home folder of that user.
    pub home: PathBuf,
    /// The program that makes the fence.
    pub fence: PathBuf,
    /// The folder of this program, which has the name of the commit that it is built from.
    pub program: PathBuf,
    /// The program that sets what a repository needs, and starts the command, for a caller without rows.
    pub prepares: PathBuf,
    /// The folder of the tools: the programs of each version lie in `<tool>/<version>/bin`.
    pub tools: PathBuf,
    /// The kernel's count of what met the memory limit of this process.
    pub events: PathBuf,
    /// How long a command may run.
    pub longest: Duration,
    /// How often a caller that waits hears so: one that hears nothing takes the machine for lost.
    pub says: Duration,
}

/// Whoever handed the order in.
struct Caller<R> {
    input: BufReader<R>,
    output: File,
}

impl<R: Read> Caller<R> {
    fn says(&mut self, line: &str) -> Result<(), ServerError> {
        writeln!(self.output, "{line}").map_err(ServerError::Caller)
    }

    /// Takes the first of the locks at `paths` that no other has, and says each `says` that all are taken.
    fn one_of(&mut self, paths: &[PathBuf], says: Duration) -> Result<File, ServerError> {
        let mut taken = Vec::new();
        for path in paths {
            let lock = File::create(path).map_err(ServerError::at(path))?;
            match lock.try_lock() {
                Ok(()) => return Ok(lock),
                Err(TryLockError::WouldBlock) => taken.push((path.clone(), lock)),
                Err(TryLockError::Error(error)) => {
                    return Err(ServerError::at(path)(error));
                }
            }
        }
        let (told, tells) = mpsc::sync_channel(1);
        for (path, lock) in taken {
            let told = told.clone();
            // One that comes later finds nobody who waits, and lets its lock go.
            thread::spawn(move || {
                let locked = lock.lock().map(|()| lock);
                told.send(locked.map_err(ServerError::at(&path)))
            });
        }
        drop(told);
        loop {
            self.says(WAITS_ONE)?;
            match tells.recv_timeout(says) {
                Ok(lock) => return lock,
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return Err(ServerError::Left),
            }
        }
    }

    /// The tree of the run's files, and the pack with what `held` lacks of them.
    fn files(&mut self, held: Option<&Sha>) -> Result<(Sha, Vec<u8>), ServerError> {
        self.says(&format!("{HOLDS}{}", held.map_or(NOTHING, Sha::as_str)))?;
        let mut line = String::new();
        self.input
            .read_line(&mut line)
            .map_err(ServerError::Caller)?;
        let (tree, size) = line
            .trim_end()
            .split_once(' ')
            .and_then(|(tree, size)| Some((tree.parse().ok()?, size.parse().ok()?)))
            .ok_or(ServerError::Left)?;
        let mut pack = Vec::new();
        let read = self.input.by_ref().take(size).read_to_end(&mut pack);
        let read = read.map_err(ServerError::Caller)?;
        match u64::try_from(read) == Ok(size) {
            true => Ok((tree, pack)),
            false => Err(ServerError::Left),
        }
    }
}

impl Server {
    /// This machine.
    pub fn here() -> Result<Server, ServerError> {
        let home =
            Home::of_env().map_err(ServerError::at(Path::new("the home folder")))?;
        let program = env::current_exe();
        let program = program.map_err(ServerError::at(Path::new("this program")))?;
        let own = Path::new("/proc/self/cgroup");
        // A system without control groups counts nothing there.
        let groups = fs::read_to_string(own)
            .if_there()
            .map_err(ServerError::at(own))?
            .unwrap_or_default();
        let group = groups.lines().find_map(|line| line.strip_prefix("0::/"));
        Ok(Server {
            home: home.path().to_owned(),
            fence: "bwrap".into(),
            program: program.parent().unwrap_or(&program).to_owned(),
            prepares: "/usr/local/bin/build-repositories".into(),
            tools: "/opt".into(),
            events: Path::new("/sys/fs/cgroup")
                .join(group.unwrap_or_default())
                .join("memory.events"),
            longest: Duration::from_secs(30 * 60),
            says: Duration::from_secs(60),
        })
    }

    /// Goes on as `words` of this program under a memory limit of its own, `memory` percent of the machine's, so a run that takes
    /// too much ends alone. At the limit the kernel ends one process, and systemd leaves the others alone.
    pub fn limited(memory: u8, words: &[&str]) -> Result<Infallible, ServerError> {
        let own = Path::new("this program");
        let program = env::current_exe().map_err(ServerError::at(own))?;
        let folder = format!("/run/user/{}", getuid().as_raw());
        let folder = env::var_os("XDG_RUNTIME_DIR").unwrap_or_else(|| folder.into());
        let within = || {
            let mut command = Command::new("systemd-run");
            command
                .args(["--user", "--scope", "--quiet"])
                .args([
                    "-p",
                    &format!("MemoryMax={memory}%"),
                    "-p",
                    "MemorySwapMax=0",
                ])
                .args(["-p", "OOMPolicy=continue"])
                .env("XDG_RUNTIME_DIR", &folder);
            command
        };
        let none = |why: &str| {
            let why = why.trim().replace('\n', " ");
            ServerError::Refused(format!("a run gets no memory limit of its own: {why}"))
        };
        let tried = within().arg("true").output_alone();
        let tried = tried.map_err(|error| none(&error.to_string()))?;
        if !tried.status.success() {
            return Err(none(&String::from_utf8_lossy(&tried.stderr)));
        }
        let error = within().arg(program).args(words).exec();
        Err(none(&error.to_string()))
    }

    /// Does the order that comes by `input`, and gives the exit code for its caller, who hears the rest by `output`. The end of
    /// `input` ends the run. `runner` starts git and the copy of a folder.
    pub fn answers(
        &self,
        input: impl Read + Send + 'static,
        output: OwnedFd,
        runner: &dyn CommandRunner,
    ) -> u8 {
        let caller = Caller {
            input: BufReader::new(input),
            output: output.into(),
        };
        let told = caller.output.try_clone();
        let fate = self.does(caller, runner).map(u8::from);
        fate.unwrap_or_else(|error| {
            if let (ServerError::Refused(why), Ok(mut output)) = (&error, told) {
                // The exit code says it too.
                writeln!(output, "{REFUSES}{why}").ok();
            }
            tracing::warn!(%error, "an order did not run to its end");
            error.code()
        })
    }

    fn does<R: Read + Send + 'static>(
        &self,
        mut caller: Caller<R>,
        runner: &dyn CommandRunner,
    ) -> Result<Fate, ServerError> {
        let order = Order::read(&mut caller.input)?;
        let answer = match &order.asks {
            Asks::Run { .. } => None,
            Asks::Read(reading)
            | Asks::Give(reading)
            | Asks::Code(reading, _)
            | Asks::Forget(reading) => Some(self.answer(&order.repo, reading)?),
        };
        match (&order.asks, &answer) {
            (Asks::Give(_), Some(answer)) => return answer.goes_to(&mut caller.output),
            (Asks::Code(_, names), Some(answer)) => {
                return answer.code_goes_to(names, &mut caller.output);
            }
            (Asks::Forget(_), Some(answer)) => return answer.is_let_go(),
            (Asks::Read(_), Some(answer)) if answer.is_there() => {
                caller.says(BEGINS)?;
                caller.says("it was read before")?;
                return Ok(Fate::Ended(0));
            }
            _ => {}
        }
        if matches!(order.asks, Asks::Run { row: None, .. }) && !self.prepares.is_file() {
            let why = format!("the machine has no {}", self.prepares.display());
            return Err(ServerError::Refused(why));
        }
        let place = Place::of(&self.home.join("work"), &order);
        fs::create_dir_all(&place.all).map_err(ServerError::at(&place.all))?;
        let lock = caller.one_of(slice::from_ref(&place.lock), self.says)?;
        // By its age an old folder is found.
        lock.set_modified(SystemTime::now())
            .map_err(ServerError::at(&place.lock))?;
        let began = Instant::now();
        place.begins(runner)?;
        // One that git no longer opens begins anew at the next run.
        let mut folder =
            RunFolder::open(&place.top, runner).inspect_err(|_| place.forgets())?;
        let taken = began.elapsed();
        let began = Instant::now();
        let (tree, pack) = caller.files(folder.held())?;
        // What it says it holds may not all be there: it begins anew at the next run.
        let commit = folder.lay(&tree, pack).inspect_err(|_| place.forgets())?;
        let laid = began.elapsed();
        let fence = Fence {
            server: self,
            place: &place,
        };
        fence.made()?;
        let (command, turn) = match (order.asks, &answer) {
            (Asks::Run { words, row: None }, _) => {
                let first = [self.prepares.display().to_string(), order.repo.to_string()];
                let words: Vec<String> = first.into_iter().chain(words).collect();
                (fence.around(&[], &words), None)
            }
            (
                Asks::Run {
                    words,
                    row: Some(row),
                },
                _,
            ) => {
                let standing = Standing { fence: &fence, row };
                let command = standing.starts((&folder, &commit), &words, runner)?;
                // One lock for the runs of all repositories.
                let alone = standing.row.alone.as_ref();
                let alone = alone.map(|name| format!("work/{name}.alone"));
                let turn =
                    alone.map(|lock| caller.one_of(&[self.home.join(lock)], self.says));
                (command, turn.transpose()?)
            }
            (Asks::Read(reading), _) => {
                let command = fence.reads(&order.repo, &reading, &commit)?;
                let turn = caller.one_of(&self.readings(), self.says)?;
                (command, Some(turn))
            }
            (Asks::Give(_) | Asks::Forget(_) | Asks::Code(..), _) => {
                return Err(ServerError::Left);
            }
        };
        place.runs()?;
        let (taken, laid) = (taken.as_millis(), laid.as_millis());
        caller.says(&format!("{TOOK}{taken} {laid}"))?;
        caller.says(BEGINS)?;
        let fate = self.runs(command, &caller.output, caller.input);
        drop(turn);
        if let (Ok(Fate::Ended(0)), Some(answer)) = (&fate, &answer) {
            answer.keeps(&place).inspect_err(|error| {
                // The exit code says only that the reading is lost.
                writeln!(&caller.output, "{error}").ok();
            })?;
        }
        drop(lock);
        fate
    }

    /// Has the program in `folder` count as used now: an old one goes by the age of its folder.
    pub fn renews(folder: &Path) -> Result<(), ServerError> {
        File::open(folder)
            .and_then(|folder| folder.set_modified(SystemTime::now()))
            .map_err(ServerError::at(folder))
    }
}

/// How often the kernel ended a process of this run, and how often it met its own limit.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Memory {
    kills: u64,
    limits: u64,
}

impl Memory {
    /// By the counts in the file `events`; none where the kernel keeps none.
    fn of(events: &Path) -> Memory {
        let told = fs::read_to_string(events).unwrap_or_default();
        let count = |name: &str| {
            let mut lines = told.lines().filter_map(|line| line.split_once(' '));
            let found = lines.find(|(event, _)| *event == name);
            found.and_then(|(_, count)| count.parse().ok()).unwrap_or(0)
        };
        Memory {
            kills: count("oom_kill"),
            limits: count("oom"),
        }
    }

    /// What became of a run whose command ended with `code`, `late` once its time was over.
    fn judges(self, code: u8, late: bool, events: &Path) -> Fate {
        let now = Memory::of(events);
        match code {
            0 => Fate::Ended(0),
            _ if now.limits != self.limits => Fate::OverMemory,
            _ if now.kills != self.kills => Fate::Lost,
            _ if late => Fate::OverTime,
            code => Fate::Ended(code),
        }
    }
}
