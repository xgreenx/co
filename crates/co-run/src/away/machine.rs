//! The call that hands a job to another machine and reads what comes back: text alone, a log and an exit code.

use std::{
    collections::VecDeque,
    fmt,
    fs,
    io::{
        self,
        BufRead as _,
        BufReader,
        Read,
        Write,
    },
    net::{
        IpAddr,
        Shutdown,
    },
    os::unix::net::UnixStream,
    path::{
        Path,
        PathBuf,
    },
    process::{
        Child,
        ChildStdin,
        Command,
        Stdio,
    },
    sync::{
        Arc,
        LazyLock,
        Mutex,
        mpsc::{
            self,
            Receiver,
            RecvTimeoutError,
        },
    },
    thread,
    time::Duration,
};

use co_core::{
    AsSeen as _,
    Exited,
    Repo,
    Sha,
    StartsAlone as _,
    Whole as _,
    Wording,
    daemon::{
        RESTART,
        Restart,
    },
    pattern,
};
use regex::Regex;
use serde::Serialize;

use super::{
    Job,
    Offers,
    Stays,
    door::{
        JOB,
        Pieces,
        REFUSED,
        Relay as _,
        Relayed,
        Side,
    },
};
use crate::{
    each::{
        Each,
        Ending,
        Mark,
    },
    report::{
        Report,
        Tested,
        Tests,
    },
    turn::NOT_NOW,
};

/// What the machine says while every place is taken: how many calls came earlier.
static WAITS: LazyLock<Regex> = pattern!(r"^waits ([0-9]{1,4})$");
/// The machine's first line of a job and its last. Both hold one word, new for each job, that the job never sees: it could
/// print an end of its own.
static STARTED: LazyLock<Regex> = pattern!(r"^started [0-9]+ ([0-9a-f]{32})$");
/// The machine's answer to a job that may go as a difference: the commit whose files it holds, where it knows, and for a
/// private repository the `main` that it keeps for the next image.
static BASE: LazyLock<Regex> =
    pattern!(r"^base (?:([0-9a-f]{40})|none)(?: main ([0-9a-f]{40}|none))?$");
/// Its answer to a `main` that it took.
static KEPT: LazyLock<Regex> = pattern!(r"^kept ([0-9a-f]{40})$");
/// Its word that it does not take a call, ever or for now, and why.
static UNTAKEN: LazyLock<Regex> = pattern!(r"^refused(?<now> for now)?: (?<why>.*)$");
static ENDED: LazyLock<Regex> = pattern!(r"^ended ([0-9a-f]{32}) ([0-9]{1,3}) [0-9]+$");

/// How the log begins once the machine works on the job; the commit follows.
const BEGUN: &str = "away: on the other machine, commit ";
/// What the log says before the `main` that the commit was merged with.
const MERGED: &str = ", merged with main at ";

/// What the machine says, before anything of the job runs, of a difference that its files do not take.
const UNAPPLIED: &str =
    "the difference does not apply to the main of the build server's image";
/// What the machine says last where it gives a job up: its end says nothing of the code.
const GIVEN_UP: [&str; 2] = [
    "the build server's image lacks what these files need",
    "the build server's machine ran out of memory",
];

/// How forge says that a compiler is not there. It ends with the same code as for a contract that does not compile.
const FORGE_LACKS: &str = "error sending request for url";
/// How cargo says that one of its commands is not there. It ends with the same code as for code that does not compile.
const CARGO_LACKS: Wording = Wording::new(
    "error: no such command: `",
    "cargo ends with 101 for each failure",
);
/// The code of a command whose program is not there, as a shell and `env` give it.
const NOT_FOUND: i32 = 127;

/// The longest piece of a line that is read at once.
const LONGEST_LINE: u64 = 200_000;
/// How long a call that is over is asked why its files did not go: the write fails as soon as nobody reads.
const UPLOAD: Duration = Duration::from_secs(1);
/// How long the program of a call may take to end after the job's last line.
const ENDS: Duration = Duration::from_secs(10);
/// How many lines are read ahead of the log.
const AHEAD: usize = 256;
/// How many of the last lines tell why a job had no end.
const TOLD: usize = 3;
/// How many characters of each.
const TOLD_LINE: usize = 200;

/// The files of a job, as they go over.
pub enum Parcel {
    /// The difference from the `main` that the machine holds, as `git apply` takes it, and what it makes of that.
    Difference(Vec<u8>, Joins),
    /// All of them, as a tar.
    Tar(Vec<u8>),
}

/// What the files are that a difference makes of the machine's `main`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Joins {
    /// The commit's: it holds all of that `main`.
    Nothing,
    /// Those of a merge with that `main`, which holds more than the commit's own.
    With(Sha),
    /// The commit's, although that `main` holds more: the two do not merge by themselves, or that `main` has the whole
    /// change already.
    Not(Sha),
}

impl Joins {
    /// The `main` that the run of `log` was tested as merged with; none where its files were the commit's own.
    pub fn main_of(log: &str) -> Option<Sha> {
        let begun = log.lines().find_map(|line| line.strip_prefix(BEGUN))?;
        let (_, main) = begun.split_once(MERGED)?;
        main.trim_end().parse().ok()
    }
}

/// The commit of a run, as its log names it.
impl fmt::Display for Joins {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Joins::Nothing => Ok(()),
            Joins::With(main) => write!(f, "{MERGED}{main}"),
            Joins::Not(main) => write!(f, ", not merged with main at {main}"),
        }
    }
}

/// What the machine holds of a job's repository, as it says before the files go.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Holds {
    /// The commit that its image was made from, where it knows.
    pub base: Option<Sha>,
    /// What it keeps for the next image of a private repository; none where it says nothing of it.
    pub main: Option<HeldMain>,
}

/// The `main` that the machine keeps for an image: none before the first came.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeldMain(Option<Sha>);

impl HeldMain {
    /// Its commit.
    pub fn commit(&self) -> Option<&Sha> {
        self.0.as_ref()
    }
}

impl Holds {
    /// What `line` says; none where it is no such answer.
    fn read(line: &str) -> Option<Holds> {
        let said = BASE.captures(line)?;
        let commit = |at| said.get(at).map(|commit| commit.as_str().parse().ok());
        Some(Holds {
            base: commit(1).flatten(),
            main: commit(2).map(HeldMain),
        })
    }
}

/// The first line of a call, which asks for the job; the files follow it.
#[derive(Serialize)]
struct Asked<'a> {
    repository: &'a Repo,
    commit: &'a Sha,
    command: &'a [String],
    send: &'static str,
    /// That strangers do not read the repository.
    private: bool,
}

/// The first line of a call that brings the `main` of a private repository; its pack follows.
#[derive(Serialize)]
struct Brings<'a> {
    repository: &'a Repo,
    commit: &'a Sha,
    private: bool,
    /// The one whose place it takes.
    keeps: Option<&'a Sha>,
}

/// How a call reaches the machine.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reach {
    /// The program of the call and its words.
    Program(Vec<String>),
    /// The socket of whoever makes the call for this process.
    Door(PathBuf),
}

/// Another machine, and how a call reaches it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Machine {
    /// The way there.
    pub call: Reach,
    /// How long it may take to say its first line.
    pub opens: Duration,
    /// How long it may then say nothing: a proof is silent until its end.
    pub silent: Duration,
    /// How many bytes of the log's start are shown as they come, and how many of its end after that.
    pub kept: usize,
}

impl Machine {
    /// The machine whose `address`, host key in `known_hosts` and `job-key` lie in `folder`. The key can hand in a job and
    /// do nothing else.
    pub fn of(folder: &Path) -> Result<Machine, Stays> {
        let address = match fs::read_to_string(folder.join("address")) {
            Ok(address) => address,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Err(Stays::Shut("there is no other machine".to_owned()));
            }
            Err(error) => {
                return Err(Stays::Here(format!(
                    "the other machine's address does not read: {error}"
                )));
            }
        };
        // Any other text could be an option of ssh, and one of those starts a program here.
        let address: IpAddr = address
            .trim()
            .parse()
            .map_err(|_| Stays::here("the other machine's address is no IP address"))?;
        let folder = folder.display();
        let known = format!("UserKnownHostsFile=\"{folder}/known_hosts\"");
        let options = [
            "BatchMode=yes",
            "ConnectTimeout=5",
            "ServerAliveInterval=15",
            "ServerAliveCountMax=4",
            "StrictHostKeyChecking=yes",
            known.as_str(),
            "GlobalKnownHostsFile=/dev/null",
            "HostKeyAlias=build-server",
            "UpdateHostKeys=no",
            "IdentitiesOnly=yes",
            "IdentityAgent=none",
            "PreferredAuthentications=publickey",
            "ClearAllForwardings=yes",
            "ForwardAgent=no",
            "ForwardX11=no",
            "PermitLocalCommand=no",
            "ControlMaster=no",
            "ControlPath=none",
        ];
        let mut call: Vec<String> = ["/usr/bin/ssh", "-F", "none", "-T", "-i"]
            .map(str::to_owned)
            .into();
        call.push(format!("{folder}/job-key"));
        call.extend(
            options
                .iter()
                .flat_map(|option| ["-o".to_owned(), (*option).to_owned()]),
        );
        call.extend(["-l", "job", "--"].map(str::to_owned));
        call.extend([address.to_string(), "job".to_owned()]);
        Ok(Machine::by(Reach::Program(call)))
    }

    /// The machine that whoever listens at `socket` calls.
    pub fn through(socket: PathBuf) -> Machine {
        Machine::by(Reach::Door(socket))
    }

    fn by(call: Reach) -> Machine {
        Machine {
            call,
            opens: Duration::from_secs(20),
            // Its jobs end after 30 minutes.
            silent: Duration::from_secs(31 * 60),
            kept: 2_000_000,
        }
    }

    /// Makes the call for the process at the other end of `caller`, which decides what goes over, and answers what it came
    /// to.
    pub fn relays(&self, caller: &UnixStream) -> io::Result<Relayed> {
        match &self.call {
            Reach::Program(call) => Machine::command(call)?.relay(caller),
            Reach::Door(_) => Err(io::Error::other("a call goes through one door")),
        }
    }

    /// The program of `call`, with nothing of what the session holds.
    fn command(call: &[String]) -> io::Result<Command> {
        let (program, words) = call
            .split_first()
            .ok_or_else(|| io::Error::other("the call has no program"))?;
        let mut command = Command::new(program);
        command
            .args(words)
            .env_clear()
            .envs([("PATH", "/usr/bin:/bin"), ("HOME", "/var/empty")]);
        Ok(command)
    }

    /// Runs `job` and gives the exit code of each command. `files` makes what goes over, told which commit the machine holds
    /// where it says one. A difference that the machine's files do not take goes once more, as all files. `parts` are the
    /// commands that the job does, in their order: each gets its own end, or why it gave none. `waits` stands while the job
    /// waits for a place there. The call is of this process's group, and ends with it.
    pub fn run(
        &self,
        job: &Job,
        files: impl Fn(&Holds) -> Result<Parcel, Stays>,
        waits: &Path,
        parts: &mut [Part<'_>],
    ) -> Result<Vec<Result<Ended, Stays>>, Stays> {
        self.call()?.run(job, files, waits, parts)
    }

    /// A call that has asked for nothing yet. It takes a second to get there, in which its caller finds out what to ask.
    pub(crate) fn call(&self) -> Result<Opened<'_>, Stays> {
        let started = self.call.start();
        let (call, to, lines) = started.map_err(|error| self.call.unstarted(&error))?;
        Ok(Opened {
            machine: self,
            call,
            to,
            lines,
        })
    }

    fn closed() -> Stays {
        Stays::Shut("the other machine is closed or silent".to_owned())
    }

    /// Why `line` in the place of a job's start sends the run elsewhere: a job that is refused is refused again, but for one
    /// that waits for its image.
    fn untaken(line: &str) -> Stays {
        let Some(refused) = UNTAKEN.captures(line) else {
            return Machine::closed();
        };
        let why = refused["why"].shown();
        match refused.name("now") {
            Some(_) => Stays::Shut(format!("the other machine is not ready: {why}")),
            None => Stays::Here(format!("the other machine refuses the job: {why}")),
        }
    }
}

/// A call that has begun, before anything went over.
pub(crate) struct Opened<'m> {
    machine: &'m Machine,
    call: Call,
    /// Where the job goes in.
    to: Input,
    /// What it says.
    lines: Receiver<String>,
}

impl Opened<'_> {
    /// [`Machine::run`] by this call.
    pub(crate) fn run(
        self,
        job: &Job,
        files: impl Fn(&Holds) -> Result<Parcel, Stays>,
        waits: &Path,
        parts: &mut [Part<'_>],
    ) -> Result<Vec<Result<Ended, Stays>>, Stays> {
        let machine = self.machine;
        if let Some(ends) = self.once(job, &files, waits, parts)? {
            return Ok(ends);
        }
        for part in parts.iter_mut() {
            Log::of(&mut *part.log, machine.kept).say("away: the other machine did not take the difference; the files go again, whole");
        }
        let whole = Job {
            shown: None,
            ..job.clone()
        };
        let ends = machine.call()?.once(&whole, &files, waits, parts)?;
        ends.ok_or_else(|| Stays::Lost(vec![UNAPPLIED.to_owned()]))
    }

    /// Brings `files`, the pack of `main` of the private repository `repo`, in the place of `kept`.
    pub(crate) fn keeps(
        self,
        (repo, main): (&Repo, &Sha),
        kept: &HeldMain,
        files: &[u8],
    ) -> Result<(), Stays> {
        let asked = Brings {
            repository: repo,
            commit: main,
            private: true,
            keeps: kept.commit(),
        };
        let mut line = serde_json::to_vec(&asked)
            .map_err(|error| Stays::Here(format!("the call is not written: {error}")))?;
        line.push(b'\n');
        let Opened {
            machine,
            call,
            mut to,
            lines,
        } = self;
        // Where the machine refuses, it reads no further: its word tells why.
        let went = to
            .write_all(&line)
            .and_then(|()| to.write_all(files))
            .and_then(|()| to.end());
        let said = lines.recv_timeout(machine.opens).map_err(|_| match went {
            Ok(()) => call.closed(),
            Err(error) => call.closed().without_files(&error),
        })?;
        match KEPT.captures(&said) {
            Some(took) if took[1] == *main.as_str() => Ok(()),
            Some(_) | None => Err(Machine::untaken(&said)),
        }
    }

    /// One call for `job`. None where its files went as a difference that the machine did not take.
    fn once(
        self,
        job: &Job,
        files: &impl Fn(&Holds) -> Result<Parcel, Stays>,
        waits: &Path,
        parts: &mut [Part<'_>],
    ) -> Result<Option<Vec<Result<Ended, Stays>>>, Stays> {
        // Of a private repository the machine has to say first that it knows it as one.
        let difference = job.shown.is_some() || job.private.is_some();
        let asked = Asked {
            repository: &job.repo,
            commit: &job.commit,
            command: &job.command,
            send: match difference {
                true => "diff",
                false => "tar",
            },
            private: job.private.is_some(),
        };
        let mut sent = serde_json::to_vec(&asked)
            .map_err(|error| Stays::Here(format!("the job is not written: {error}")))?;
        sent.push(b'\n');
        let Opened {
            machine,
            mut call,
            mut to,
            lines,
        } = self;
        let mut heard = Heard {
            job,
            said: Said {
                lines,
                patience: machine.opens,
                silent: machine.silent,
            },
            joins: Joins::Nothing,
            each: (parts.len() > 1).then(|| Each::of(&job.commit)),
            report: Report::of(&job.commit),
            at: 0,
            parts: parts
                .iter_mut()
                .map(|part| Heeded {
                    command: part.command,
                    log: Log::of(&mut *part.log, machine.kept),
                    offers: &mut *part.offers,
                    tests: Tests::of(part.command, &job.runners),
                    lacks: false,
                    has_begun: false,
                    ending: None,
                    told: VecDeque::new(),
                })
                .collect(),
        };
        // A machine that is closed ends the call before it read all, and says so by its silence.
        let told = to.write_all(&sent);
        let parcel = match difference {
            true => {
                let first = told
                    .ok()
                    .and_then(|()| heard.place(waits))
                    .ok_or_else(|| call.closed())?;
                let mut holds =
                    Holds::read(&first).ok_or_else(|| Machine::untaken(&first))?;
                // A job whose difference it did not take goes whole, a private one too, which asks this way each time.
                if job.shown.is_none() {
                    holds.base = None;
                }
                files(&holds)?
            }
            false => files(&Holds::default())?,
        };
        if let Parcel::Difference(_, joins) = &parcel {
            heard.joins = joins.clone();
        }
        let (went, upload) = mpsc::channel();
        thread::spawn(move || {
            let goes = move || {
                let (kind, bytes) = match &parcel {
                    Parcel::Difference(bytes, _) => ("diff\n", bytes),
                    Parcel::Tar(bytes) => ("tar\n", bytes),
                };
                if difference {
                    to.write_all(kind.as_bytes())?;
                }
                to.write_all(bytes)?;
                to.end()
            };
            // Nobody waits for it once the job has its end.
            let _ = went.send(goes());
        });
        heard
            .end(&mut call, waits)
            .map_err(|stays| match upload.recv_timeout(UPLOAD) {
                Ok(Err(error)) => stays.without_files(&error),
                Ok(Ok(())) | Err(_) => stays,
            })
    }
}

impl Reach {
    /// A connection to `socket`, waited for as long as whoever listens there takes to start again.
    fn knock(socket: &Path) -> io::Result<UnixStream> {
        let mut restart: Option<Restart> = None;
        loop {
            let error = match UnixStream::connect(socket) {
                Ok(stream) => return Ok(stream),
                Err(error) => error,
            };
            let again = match restart.as_mut() {
                Some(restart) => restart.wait(),
                // Watched from the first miss, then tried again at once: a start between the two is not missed.
                None => {
                    restart = socket
                        .parent()
                        .and_then(|folder| Restart::of(folder, RESTART).ok());
                    restart.is_some()
                }
            };
            if !again {
                return Err(error);
            }
        }
    }

    /// Why a call that `error` stopped sends the run elsewhere: a door that is shut opens again.
    fn unstarted(&self, error: &io::Error) -> Stays {
        let why = format!("the call does not start: {error}");
        match self {
            Reach::Program(_) => Stays::Here(why),
            Reach::Door(_) => Stays::Shut(why),
        }
    }

    /// The call, its input and the lines it says.
    fn start(&self) -> io::Result<(Call, Input, Receiver<String>)> {
        match self {
            Reach::Program(call) => {
                let mut command = Machine::command(call)?;
                command
                    .stdin(Stdio::piped())
                    .stdout(Stdio::piped())
                    .stderr(Stdio::null());
                let mut child = command.start_alone()?;
                let (Some(input), Some(output)) =
                    (child.stdin.take(), child.stdout.take())
                else {
                    return Err(io::Error::other("the call has no input or output"));
                };
                let lines = Call::lines(output);
                Ok((Call::Child(child), Input::Child(input), lines))
            }
            Reach::Door(socket) => {
                let mut stream = Reach::knock(socket)?;
                stream.write_all(JOB)?;
                let side = Side::of(stream.try_clone()?);
                let input = Input::Door(Pieces(stream.try_clone()?));
                let code = side.code();
                Ok((Call::Door { stream, code }, input, Call::lines(side)))
            }
        }
    }
}

/// Where a job goes in.
enum Input {
    Child(ChildStdin),
    Door(Pieces<UnixStream>),
}

impl Input {
    /// Says that nothing more comes.
    fn end(self) -> io::Result<()> {
        match self {
            Input::Child(input) => {
                drop(input);
                Ok(())
            }
            Input::Door(pieces) => pieces.end(0),
        }
    }
}

impl Write for Input {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        match self {
            Input::Child(input) => input.write(bytes),
            Input::Door(pieces) => pieces.write(bytes),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match self {
            Input::Child(input) => input.flush(),
            Input::Door(pieces) => pieces.flush(),
        }
    }
}

/// A call under way, which ends with this value.
enum Call {
    Child(Child),
    Door {
        stream: UnixStream,
        /// The call's exit code, behind the last of what it says.
        code: Arc<Mutex<Option<i32>>>,
    },
}

impl Call {
    /// Its exit code, once it said its last line; none for a program that does not end within [`ENDS`]. A call
    /// through the door has its code before its output closes.
    fn code(&mut self) -> Option<i32> {
        match self {
            Call::Child(child) => {
                Exited::watch(child).within(ENDS).ok()?.ok()?;
                child.wait().ok()?.code()
            }
            Call::Door { code, .. } => *code.lock().whole(),
        }
    }

    /// Why a call that ended without a word sends the run elsewhere.
    fn closed(&self) -> Stays {
        match self {
            Call::Door { code, .. } if *code.lock().whole() == Some(REFUSED) => {
                Stays::Shut("the other machine refuses the sign-in".to_owned())
            }
            Call::Child(_) | Call::Door { .. } => Machine::closed(),
        }
    }

    /// The lines that `out` says, a very long one in pieces.
    fn lines(out: impl Read + Send + 'static) -> Receiver<String> {
        let (told, lines) = mpsc::sync_channel(AHEAD);
        thread::spawn(move || {
            let mut out = BufReader::new(out);
            let mut line = Vec::new();
            while out
                .by_ref()
                .take(LONGEST_LINE)
                .read_until(b'\n', &mut line)
                .is_ok_and(|read| read > 0)
            {
                let text =
                    String::from_utf8_lossy(line.strip_suffix(b"\n").unwrap_or(&line))
                        .into_owned();
                line.clear();
                if told.send(text).is_err() {
                    return;
                }
            }
        });
        lines
    }
}

impl Drop for Call {
    fn drop(&mut self) {
        // One that ended already is no fault.
        match self {
            Call::Child(child) => {
                let _ = child.kill();
                let _ = child.wait();
            }
            Call::Door { stream, .. } => {
                let _ = stream.shutdown(Shutdown::Both);
            }
        }
    }
}

/// The lines that come, each within the time the machine has for it.
struct Said {
    lines: Receiver<String>,
    /// The time for the next one.
    patience: Duration,
    /// The time for each after the first.
    silent: Duration,
}

impl Said {
    /// The next line; none once the call has ended or was silent for too long.
    fn next(&mut self) -> Result<String, RecvTimeoutError> {
        let line = self.lines.recv_timeout(self.patience);
        self.patience = self.silent;
        line
    }
}

/// The file that stands while a run waits for its place, by which the queue's list tells it from one that runs.
struct Waits<'a>(&'a Path);

impl Drop for Waits<'_> {
    fn drop(&mut self) {
        if let Err(error) = fs::remove_file(self.0) {
            tracing::warn!(path = %self.0.display(), %error, "co run: a run is still listed as one that waits");
        }
    }
}

/// One of the commands of a job, with where what it says goes.
pub struct Part<'a> {
    /// Its words, as the machine starts them.
    pub command: &'a [String],
    /// Its log.
    pub log: &'a mut dyn Write,
    /// What the compiler offers in it.
    pub offers: &'a mut Offers,
}

/// What the machine says of a job, as it is read.
struct Heard<'a> {
    job: &'a Job,
    said: Said,
    /// What the files are that went over.
    joins: Joins,
    /// How the lines are told by which the output goes from one part to the next; none for a job of one command.
    each: Option<Each>,
    /// How the lines are told by which a program's report comes.
    report: Report,
    /// Whose output comes now.
    at: usize,
    parts: Vec<Heeded<'a>>,
}

/// A part of a job, as its output is read.
struct Heeded<'a> {
    command: &'a [String],
    log: Log<'a>,
    offers: &'a mut Offers,
    tests: Tests,
    /// Whether forge says that a compiler is not there.
    lacks: bool,
    /// Whether it began, in a job of several commands.
    has_begun: bool,
    /// How it ended, in a job of several commands; none before.
    ending: Option<Ending>,
    /// The last [`TOLD`] of the lines that a reader got.
    told: VecDeque<String>,
}

impl Heard<'_> {
    /// Writes what is left of each log.
    fn log_ends(&mut self) {
        for part in &mut self.parts {
            part.log.end();
        }
    }

    /// The last lines of the part whose output came last.
    fn told(&self) -> Vec<String> {
        let told = self.parts.get(self.at).into_iter();
        let told = told.flat_map(|part| part.told.iter().rev());
        told.map(|line| line.plain().chars().take(TOLD_LINE).collect())
            .collect()
    }

    /// That the job has no end of its own, with its last lines.
    fn lost(&self) -> Stays {
        Stays::Lost(self.told())
    }

    /// Writes a line of this process into the log of the part whose output comes now.
    fn say(&mut self, line: &str) {
        if let Some(part) = self.parts.get_mut(self.at) {
            part.log.say(line);
        }
    }

    /// What the machine says next beside how many calls stand before this one.
    fn place(&mut self, waits: &Path) -> Option<String> {
        let mut before = None;
        let mut stands = None;
        loop {
            let line = self.said.next().ok()?;
            let Some(count) = WAITS
                .captures(&line)
                .map(|found| found[1].parse::<u16>().unwrap_or(u16::MAX))
            else {
                return Some(line);
            };
            if stands.is_none() && fs::write(waits, "").is_ok() {
                stands = Some(Waits(waits));
            }
            if before.replace(count) != Some(count) {
                self.say(&format!(
                    "away: waits for a place on the other machine, {count} before it"
                ));
            }
        }
    }

    /// Puts what a reader gets of `line` into the log of its part, which begins with `begun`.
    fn keeps(&mut self, line: &str, begun: &str) {
        let part = match self.each.as_ref().and_then(|each| each.read(line)) {
            Some(Mark::Begins(at)) => {
                self.at = at;
                if let Some(part) = self.parts.get_mut(at) {
                    part.has_begun = true;
                }
                self.say(begun);
                return;
            }
            Some(Mark::Ended(at, ending)) => {
                if let Some(part) = self.parts.get_mut(at) {
                    part.ending = Some(ending);
                    part.log.end();
                }
                return;
            }
            None => self.parts.get_mut(self.at),
        };
        let mark = self.report.read(line);
        let Some(part) = part else {
            return;
        };
        let Some(mark) = mark else {
            return part.keeps(line);
        };
        for line in part.tests.mark(mark) {
            part.log.add(line);
        }
    }

    /// The end of each part. None where the job's files went as a difference that the machine did not take.
    fn end(
        mut self,
        call: &mut Call,
        waits: &Path,
    ) -> Result<Option<Vec<Result<Ended, Stays>>>, Stays> {
        let first = self.place(waits).ok_or_else(|| call.closed())?;
        let started = STARTED
            .captures(&first)
            .ok_or_else(|| Machine::untaken(&first))?;
        let word = &started[1];
        let begun = format!("{BEGUN}{}{}", self.job.commit, self.joins);
        if self.each.is_none() {
            self.say(&begun);
        }
        // The machine's own end is its last line, which is no part of the log.
        let mut held: Option<String> = None;
        let mut unapplied = false;
        let last = loop {
            match self.said.next() {
                Ok(line) => {
                    unapplied |= line == UNAPPLIED;
                    if let Some(line) = held.replace(line) {
                        self.keeps(&line, &begun);
                    }
                }
                Err(RecvTimeoutError::Disconnected) => break held,
                Err(RecvTimeoutError::Timeout) => {
                    if let Some(line) = held.take() {
                        self.keeps(&line, &begun);
                    }
                    break None;
                }
            }
        };
        let end = last.as_deref().and_then(|last| ENDED.captures(last));
        let code = end
            .filter(|end| end[1] == *word)
            .and_then(|end| end[2].parse::<u8>().ok())
            .map(i32::from);
        if code.is_none() && self.job.shown.is_some() && unapplied {
            self.log_ends();
            return Ok(None);
        }
        // It says so right behind what the job wrote last, which may be half a line.
        let given_up = last.as_deref().filter(|_| code.is_none()).and_then(|last| {
            let mut reasons = GIVEN_UP.into_iter();
            reasons.find(|why| last.ends_with(why))
        });
        // The call ends with the job's code too.
        let ended = code.filter(|code| call.code() == Some(*code));
        if let Some(last) = last.filter(|_| ended.is_none()) {
            self.keeps(&last, &begun);
        }
        self.log_ends();
        if let Some(why) = given_up {
            return Err(Stays::Here(why.to_owned()));
        }
        let code = ended.ok_or_else(|| self.lost())?;
        if self.each.is_none() {
            let told = self.parts.into_iter().map(|part| part.told(code, None));
            return Ok(Some(told.collect()));
        }
        let is_cut = self
            .parts
            .iter()
            .any(|part| part.has_begun && part.ending.is_none());
        let is_whole = self.parts.iter().all(|part| part.ending.is_some());
        let mut endings = self.parts.iter().filter_map(|part| part.ending);
        let all_passed = endings.all(|end| end.code == 0);
        // Its script may fail before a command or after the last one: the next time it would again. One that says "not now", or
        // that calls passed what did not pass, tells nothing of them.
        let is_known = match code {
            0 => is_whole && all_passed,
            NOT_NOW => is_cut || is_whole,
            _ => true,
        };
        if !is_known {
            return Err(self.lost());
        }
        let last = self.told().join(" / ");
        let told = self.parts.into_iter().map(|mut part| match part.ending {
            Some(end) => part.told(end.code, Some(end.took)),
            // The machine ended the job in it, as it does past its time.
            None if part.has_begun => part.told(code, None),
            None if is_cut => Err(Stays::Here(format!(
                "it was not reached: the machine ended the job with {code} in a command before it"
            ))),
            None => {
                part.log.say(&format!(
                    "away: ended with {code} before it began, in the script of the other machine; its last lines: {last}"
                ));
                Ok(Ended {
                    code,
                    tested: Some(Tested::Nothing),
                })
            }
        });
        Ok(Some(told.collect()))
    }
}

impl Heeded<'_> {
    /// Puts what a reader gets of `line` into the log, and counts its tests.
    fn keeps(&mut self, line: &str) {
        for line in self.offers.read(line) {
            self.tests.line(&line);
            self.lacks |= self.command.names("forge") && line.contains(FORGE_LACKS)
                || self.command.names("cargo") && CARGO_LACKS.is_in(&line);
            if !line.trim().is_empty() {
                self.told.truncate(TOLD - 1);
                self.told.push_front(line.clone());
            }
            self.log.add(line);
        }
    }

    /// Its end with `code`, once its log says so. `took` is its own time in a job of several commands.
    fn told(mut self, code: i32, took: Option<Duration>) -> Result<Ended, Stays> {
        let tested = self.tests.tested();
        let ran = match tested {
            Some(Tested::Ran(ran)) => ran,
            _ => 0,
        };
        if ran == 0 {
            if code == NOT_FOUND {
                return Err(Stays::here("the other machine lacks a program of it"));
            }
            // A test may print the same words, once what it needs is there.
            if code != 0 && (self.lacks || self.tests.lacks) {
                return Err(Stays::here(
                    "the other machine lacks a dependency of this commit",
                ));
            }
            if code != 0 && self.tests.unstarted {
                return Err(Stays::here(
                    "the browser tests did not start on the other machine",
                ));
            }
            if tested == Some(Tested::Ran(0)) && !self.tests.broke {
                return Err(Stays::here("no test ran on the other machine's Linux"));
            }
        }
        let tests = tested.unwrap_or(Tested::Unknown).told();
        let tests = tests.map_or(String::new(), |tests| format!("; {tests}"));
        let unbuilt = match self.command.names("cargo") {
            true => ": code for macOS alone was not built",
            false => "",
        };
        let took = took.map_or(String::new(), |took| {
            format!("; it took {} s", took.as_secs())
        });
        self.log.say(&format!(
            "away: ended with {code}{tests}, on Linux{unbuilt}{took}"
        ));
        Ok(Ended { code, tested })
    }
}

/// How a command ended on the machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ended {
    /// Its exit code.
    pub code: i32,
    /// What is known of its tests; none where neither the machine nor a line of the output tells of any.
    pub tested: Option<Tested>,
}

/// The words of a command.
trait Words {
    /// Whether `program` is one of them.
    fn names(&self, program: &str) -> bool;
}

impl Words for [String] {
    fn names(&self, program: &str) -> bool {
        self.iter().any(|word| word == program)
    }
}

/// The log of a job: its first part goes out as it comes, its last part at the end.
struct Log<'a> {
    out: &'a mut dyn Write,
    kept: usize,
    shown: usize,
    last: VecDeque<String>,
    held: usize,
    left_out: bool,
}

impl<'a> Log<'a> {
    fn of(out: &'a mut dyn Write, kept: usize) -> Log<'a> {
        Log {
            out,
            kept,
            shown: 0,
            last: VecDeque::new(),
            held: 0,
            left_out: false,
        }
    }

    /// Writes a line. One that is not written changes nothing of how the run ended.
    fn say(&mut self, line: &str) {
        let written = writeln!(self.out, "{line}").and_then(|()| self.out.flush());
        if let Err(error) = written {
            tracing::warn!(%error, "co run: a line of the log is not written");
        }
    }

    fn add(&mut self, line: String) {
        let size = line.len() + 1;
        if self.shown < self.kept {
            self.shown += size;
            return self.say(&line);
        }
        self.held += size;
        self.last.push_back(line);
        while self.held > self.kept
            && let Some(gone) = self.last.pop_front()
        {
            self.held -= gone.len() + 1;
            self.left_out = true;
        }
    }

    fn end(&mut self) {
        if self.left_out {
            self.say("away: the middle of the log is left out");
        }
        for line in std::mem::take(&mut self.last) {
            self.say(&line);
        }
    }
}
