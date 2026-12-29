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
    Repo,
    Sha,
    StartsAlone as _,
    Whole as _,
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

/// What the machine says while every place is taken: how many calls came earlier.
static WAITS: LazyLock<Regex> = pattern!(r"^waits ([0-9]{1,4})$");
/// The machine's first line of a job and its last. Both hold one word, new for each job, that the job never sees: it could
/// print an end of its own.
static STARTED: LazyLock<Regex> = pattern!(r"^started [0-9]+ ([0-9a-f]{32})$");
/// The machine's answer to a job that may go as a difference: the commit whose files it holds, where it knows.
static BASE: LazyLock<Regex> = pattern!(r"^base (?:([0-9a-f]{40})|none)$");
static ENDED: LazyLock<Regex> = pattern!(r"^ended ([0-9a-f]{32}) ([0-9]{1,3}) [0-9]+$");

/// How the log begins once the machine works on the job; the commit follows.
const BEGUN: &str = "away: on the other machine, commit ";
/// What the log says before the `main` that the commit was merged with.
const MERGED: &str = ", merged with main at ";

/// What the machine says, before anything of the job runs, of a difference that its files do not take.
const UNAPPLIED: &str =
    "the difference does not apply to the main of the build server's image";

/// How each test runner tells what it ran: every number of a match counts.
static RESULTS: [LazyLock<Regex>; 6] = [
    pattern!(r"test result: .* ([0-9]+) passed; ([0-9]+) failed"),
    pattern!(r"^ *Summary .* ([0-9]+) tests? run:"),
    pattern!(r"^ +([0-9]+) (?:passed|failed|flaky)\b"),
    pattern!(r"^Ran .*: ([0-9]+) tests passed, ([0-9]+) failed"),
    pattern!(r"\bTests +(?:([0-9]+) failed(?: \| ([0-9]+) passed)?|([0-9]+) passed)"),
    pattern!(r"^No tests (?:found|match)"),
];

/// The longest piece of a line that is read at once.
const LONGEST_LINE: u64 = 200_000;
/// How many lines are read ahead of the log.
const AHEAD: usize = 256;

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
    /// The commit's, although that `main` holds more: the two do not merge by themselves, that `main` has the whole change
    /// already, or a trial changes what it changed.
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

/// The first line of a call, which asks for the job; the files follow it.
#[derive(Serialize)]
struct Asked<'a> {
    repository: &'a Repo,
    commit: &'a Sha,
    command: &'a [String],
    send: &'static str,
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

    /// Runs `job` and gives the exit code of its command. `files` makes what goes over, told which commit the machine holds
    /// where it says one. A difference that the machine's files do not take goes once more, as all files. The log goes to
    /// `log`, and what the compiler offers in it to `offers`; `waits` stands while the job waits for a place there. The call
    /// is of this process's group, and ends with it.
    pub fn run(
        &self,
        job: &Job,
        files: impl Fn(Option<&Sha>) -> Result<Parcel, Stays>,
        waits: &Path,
        (offers, log): (&mut Offers, &mut impl Write),
    ) -> Result<i32, Stays> {
        if let Some(code) = self.once(job, &files, waits, (offers, log))? {
            return Ok(code);
        }
        Log::of(log, self.kept).say("away: the other machine did not take the difference; the files go again, whole");
        let whole = Job {
            shown: None,
            ..job.clone()
        };
        let code = self.once(&whole, &files, waits, (offers, log))?;
        code.ok_or_else(Machine::lost)
    }

    /// One call for `job`. None where its files went as a difference that the machine did not take.
    fn once(
        &self,
        job: &Job,
        files: &impl Fn(Option<&Sha>) -> Result<Parcel, Stays>,
        waits: &Path,
        (offers, log): (&mut Offers, &mut impl Write),
    ) -> Result<Option<i32>, Stays> {
        let difference = job.shown.is_some();
        let asked = Asked {
            repository: &job.repo,
            commit: &job.commit,
            command: &job.command,
            send: match difference {
                true => "diff",
                false => "tar",
            },
        };
        let mut sent = serde_json::to_vec(&asked)
            .map_err(|error| Stays::Here(format!("the job is not written: {error}")))?;
        sent.push(b'\n');
        let (mut call, mut to, lines) = self
            .call
            .start()
            .map_err(|error| self.call.unstarted(&error))?;
        let mut heard = Heard {
            job,
            said: Said {
                lines,
                patience: self.opens,
                silent: self.silent,
            },
            log: Log::of(log, self.kept),
            joins: Joins::Nothing,
            offers,
        };
        // A machine that is closed ends the call before it read all, and says so by its silence.
        let told = to.write_all(&sent);
        let parcel = match difference {
            true => {
                let first = told
                    .ok()
                    .and_then(|()| heard.place(waits))
                    .ok_or_else(|| call.closed())?;
                let base = BASE
                    .captures(&first)
                    .ok_or_else(|| Machine::untaken(&first))?;
                let base = base.get(1).and_then(|base| base.as_str().parse().ok());
                files(base.as_ref())?
            }
            false => files(None)?,
        };
        if let Parcel::Difference(_, joins) = &parcel {
            heard.joins = joins.clone();
        }
        thread::spawn(move || {
            let (kind, bytes) = match &parcel {
                Parcel::Difference(bytes, _) => ("diff\n", bytes),
                Parcel::Tar(bytes) => ("tar\n", bytes),
            };
            if difference {
                to.write_all(kind.as_bytes())?;
            }
            to.write_all(bytes)?;
            to.end()
        });
        heard.end(&mut call, waits)
    }

    fn closed() -> Stays {
        Stays::Shut("the other machine is closed or silent".to_owned())
    }

    /// Why `line` in the place of a job's start sends the run elsewhere: a job that is refused is refused again.
    fn untaken(line: &str) -> Stays {
        match line.strip_prefix("refused: ") {
            Some(why) => Stays::Here(format!(
                "the other machine refuses the job: {}",
                why.shown()
            )),
            None => Machine::closed(),
        }
    }

    fn lost() -> Stays {
        Stays::Shut("the other machine was lost before the end".to_owned())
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
    /// Its exit code, once it said its last line.
    fn code(&mut self) -> Option<i32> {
        match self {
            Call::Child(child) => child.wait().ok()?.code(),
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

/// What the machine says of a job, as it is read.
struct Heard<'a, W: Write> {
    job: &'a Job,
    said: Said,
    log: Log<'a, W>,
    joins: Joins,
    offers: &'a mut Offers,
}

impl<W: Write> Heard<'_, W> {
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
                self.log.say(&format!(
                    "away: waits for a place on the other machine, {count} before it"
                ));
            }
        }
    }

    /// Puts what a reader gets of `line` into the log, and counts its tests in `ran`.
    fn keeps(&mut self, line: &str, ran: &mut Ran) {
        for line in self.offers.read(line) {
            ran.read(&line, self.job);
            self.log.add(line);
        }
    }

    /// The exit code of the job. None where its files went as a difference that the machine did not take.
    fn end(mut self, call: &mut Call, waits: &Path) -> Result<Option<i32>, Stays> {
        let first = self.place(waits).ok_or_else(|| call.closed())?;
        let started = STARTED
            .captures(&first)
            .ok_or_else(|| Machine::untaken(&first))?;
        let word = &started[1];
        self.log
            .say(&format!("{BEGUN}{}{}", self.job.commit, self.joins));
        let mut ran = Ran::default();
        // The machine's own end is its last line, which is no part of the log.
        let mut held: Option<String> = None;
        let mut unapplied = false;
        let last = loop {
            match self.said.next() {
                Ok(line) => {
                    unapplied |= line == UNAPPLIED;
                    if let Some(line) = held.replace(line) {
                        self.keeps(&line, &mut ran);
                    }
                }
                Err(RecvTimeoutError::Disconnected) => break held,
                Err(RecvTimeoutError::Timeout) => break None,
            }
        };
        self.log.end();
        let end = last.as_deref().and_then(|last| ENDED.captures(last));
        let code = end
            .filter(|end| end[1] == *word)
            .and_then(|end| end[2].parse::<u8>().ok())
            .map(i32::from);
        if code.is_none() && self.job.shown.is_some() && unapplied {
            return Ok(None);
        }
        // The call ends with the job's code too.
        let ended = code.filter(|code| call.code() == Some(*code));
        let code = ended.ok_or_else(Machine::lost)?;
        let tests = ran.tests.unwrap_or(0);
        if tests == 0 {
            // A test may print the same words, once what it needs is there.
            if code != 0 && ran.lacks {
                return Err(Stays::here(
                    "the other machine lacks a dependency of this commit",
                ));
            }
            if code != 0 && self.job.runs("playwright") {
                return Err(Stays::here(
                    "the browser tests did not start on the other machine",
                ));
            }
            if ran.tests.is_some() {
                return Err(Stays::here("no test ran on the other machine's Linux"));
            }
        }
        let unbuilt = match self.job.runs("cargo") {
            true => ": code for macOS alone was not built",
            false => "",
        };
        self.log.say(&format!(
            "away: ended with {code}; {tests} tests ran, on Linux{unbuilt}"
        ));
        Ok(Some(code))
    }
}

/// What the lines of a log tell of the tests.
#[derive(Default)]
struct Ran {
    /// How many ran; none where no line tells of any.
    tests: Option<u64>,
    /// Whether something the build needs is missing there.
    lacks: bool,
}

impl Ran {
    fn read(&mut self, line: &str, job: &Job) {
        for found in RESULTS.iter().flat_map(|result| result.captures_iter(line)) {
            let numbers = found.iter().skip(1).flatten();
            let ran: u64 = numbers
                .filter_map(|number| number.as_str().parse::<u64>().ok())
                .sum();
            self.tests = Some(self.tests.unwrap_or(0).saturating_add(ran));
        }
        let missing = match job.runs("cargo") {
            true => "offline",
            false if job.runs("forge") => "error sending request for url",
            false => return,
        };
        self.lacks |= line.contains(missing);
    }
}

impl Job {
    /// Whether `program` is a word of the command.
    fn runs(&self, program: &str) -> bool {
        self.command.iter().any(|word| word == program)
    }
}

/// The log of a job: its first part goes out as it comes, its last part at the end.
struct Log<'a, W: Write> {
    out: &'a mut W,
    kept: usize,
    shown: usize,
    last: VecDeque<String>,
    held: usize,
    left_out: bool,
}

impl<W: Write> Log<'_, W> {
    fn of(out: &mut W, kept: usize) -> Log<'_, W> {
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
