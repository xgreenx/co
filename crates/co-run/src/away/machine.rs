//! The call that hands a job to another machine and reads what comes back: text alone, a log and an exit code.

use std::{
    collections::VecDeque,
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

use super::{
    Asks,
    BEGINS,
    Carries,
    Fate,
    HOLDS,
    Job,
    LACKS,
    NOT_THERE,
    Offers,
    Order,
    Stays,
    door::{
        AtDoor,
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
    entry::Limit,
    report::{
        Report,
        Tested,
        Tests,
    },
    turn::NOT_NOW,
};

/// What the machine says while every place is taken: how many calls came earlier.
static WAITS: LazyLock<Regex> = pattern!(r"^waits ([0-9]{1,4})$");
/// Its word that it does not take a call, and why.
static UNTAKEN: LazyLock<Regex> = pattern!(r"^refused: (?<why>.*)$");
/// How long the folder and the files took there, in milliseconds.
static TAKEN: LazyLock<Regex> =
    pattern!(r"^took (?<folder>[0-9]{1,9}) (?<files>[0-9]{1,9})$");

/// How much of its memory one run may take, in percent. Two at their limit still fit into what the runs may take together; three
/// may not.
pub(crate) const MEMORY: u8 = 40;
/// How the log begins once the machine works on the job; the commit follows.
const BEGUN: &str = "away: on the other machine, commit ";

/// The code of a command whose program is not there, as a shell and `env` give it.
const NOT_FOUND: i32 = 127;

/// The longest piece of a line that is read at once.
const LONGEST_LINE: u64 = 200_000;
/// How long the program of a call may take to end after the job's last line.
const ENDS: Duration = Duration::from_secs(10);
/// How many lines are read ahead of the log.
const AHEAD: usize = 256;
/// How many of the last lines tell why a job had no end.
const TOLD: usize = 3;
/// How many characters of each.
const TOLD_LINE: usize = 200;

/// How a call reaches the machine.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reach {
    /// The program of the call and its words.
    Program(Vec<String>),
    /// The socket of whoever makes the call for this process, to the program there of this commit.
    Door(PathBuf, Sha),
}

/// Another machine, and how a call reaches it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Machine {
    /// The way to its program.
    pub call: Reach,
    /// How long it may take to say its first line.
    pub opens: Duration,
    /// How long it may then say nothing: a proof is silent until its end.
    pub silent: Duration,
    /// How many bytes of the log's start are shown as they come, and how many of its end after that.
    pub kept: usize,
}

impl Machine {
    /// The address of the machine that `folder` describes.
    pub(crate) fn address(folder: &Path) -> Result<IpAddr, Stays> {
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
        address
            .trim()
            .parse()
            .map_err(|_| Stays::here("the other machine's address is no IP address"))
    }

    /// The machine whose `address`, host key in `known_hosts` and `run-key` lie in `folder`, with its program built from `co`; none is
    /// there of a `co` that knows no commit.
    pub fn of(folder: &Path, co: Option<&Sha>) -> Result<Machine, Stays> {
        let Some(co) = co else {
            Machine::address(folder)?;
            return Err(Stays::here(
                "this co is built from no commit, so the other machine has no part of it",
            ));
        };
        let call = Machine::starts(folder, co)?;
        Ok(Machine::by(Reach::Program(call)))
    }

    /// The machine that whoever listens at `socket` calls, with its program built from `co`.
    pub fn through(socket: PathBuf, co: Sha) -> Machine {
        Machine::by(Reach::Door(socket, co))
    }

    /// The call of ssh that starts the program built from `co` on the machine that `folder` describes. One that has none says so.
    pub(crate) fn starts(folder: &Path, co: &Sha) -> Result<Vec<String>, Stays> {
        let program = format!("programs/{co}/co");
        Machine::ssh(
            folder,
            format!(
                "[ -x {program} ] || {{ echo '{LACKS}'; exit {NOT_THERE}; }}; exec {program} server run --memory {MEMORY}"
            ),
        )
    }

    /// The call of ssh that has the shell of the machine that `folder` describes do `words`. It trusts the pinned key alone.
    pub(crate) fn ssh(folder: &Path, words: String) -> Result<Vec<String>, Stays> {
        let address = Machine::address(folder)?;
        let own = |name: &str| folder.join(name).display().to_string();
        let (key, hosts) = (own("run-key"), own("known_hosts"));
        let settings = [
            "IdentitiesOnly=yes",
            "BatchMode=yes",
            "ConnectTimeout=10",
            "StrictHostKeyChecking=yes",
            &format!("UserKnownHostsFile=\"{hosts}\""),
            "HostKeyAlias=build-server",
            "HostKeyAlgorithms=ssh-ed25519",
            "ServerAliveInterval=15",
            "ServerAliveCountMax=4",
        ]
        .map(str::to_owned);
        let first = ["/usr/bin/ssh", "-F", "/dev/null", "-T", "-a", "-x", "-i"];
        let mut call: Vec<String> = first.map(str::to_owned).into();
        call.push(key);
        for setting in settings {
            call.extend(["-o".to_owned(), setting]);
        }
        call.extend([format!("dev@{address}"), words]);
        Ok(call)
    }

    pub(crate) fn by(call: Reach) -> Machine {
        Machine {
            call,
            // The files go over before it. A machine that does not answer ends the call within seconds.
            opens: Duration::from_secs(10 * 60),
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
            Reach::Door(..) => Err(io::Error::other("a call goes through one door")),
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

    /// Runs `job` on `files`, and gives what each command came to. `parts` are the commands that the job does, in their
    /// order: each gets its own end, or why it gave none. `waits` stands while the job waits for its folder there. The call is
    /// of this process's group, and ends with it.
    pub fn run(
        &self,
        job: &Job,
        files: &dyn Carries,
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

    /// Why `line` in the place of a job's start sends the run elsewhere: a job that is refused is refused again.
    fn untaken(line: &str) -> Stays {
        UNTAKEN
            .captures(line)
            .map_or_else(Machine::closed, |refused| {
                Stays::Here(format!(
                    "the other machine refuses the job: {}",
                    refused["why"].shown()
                ))
            })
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

/// Why a job has no end of its own.
pub(crate) enum Unrun {
    /// The machine lacks the program of this version, and has taken nothing.
    Lacks,
    /// Anything else.
    Stays(Stays),
}

impl From<Stays> for Unrun {
    fn from(why: Stays) -> Unrun {
        Unrun::Stays(why)
    }
}

impl Opened<'_> {
    /// [`Machine::run`] by this call. A machine that lacks the program gets it first, and the job goes there once more.
    pub(crate) fn run(
        self,
        job: &Job,
        files: &dyn Carries,
        waits: &Path,
        parts: &mut [Part<'_>],
    ) -> Result<Vec<Result<Ended, Stays>>, Stays> {
        let machine = self.machine;
        let asks = || Asks::Run {
            words: job.command.clone(),
            row: job.row.clone(),
        };
        match self.asks((job, asks()), files, waits, parts) {
            Ok(ends) => return Ok(ends),
            Err(Unrun::Stays(why)) => return Err(why),
            Err(Unrun::Lacks) => {}
        }
        for part in &mut *parts {
            let mut log = Log::of(&mut *part.log, machine.kept);
            log.say("away: the other machine builds its part of this version first");
        }
        let stands = Waits::at(waits);
        machine.call.installs()?;
        drop(stands);
        let again = machine.call()?.asks((job, asks()), files, waits, parts);
        again.map_err(|why| match why {
            Unrun::Lacks => Stays::here("the other machine still lacks this version"),
            Unrun::Stays(why) => why,
        })
    }

    /// Has the machine do `asks`, for the names of `job`.
    pub(crate) fn asks(
        self,
        (job, asks): (&Job, Asks),
        files: &dyn Carries,
        waits: &Path,
        parts: &mut [Part<'_>],
    ) -> Result<Vec<Result<Ended, Stays>>, Unrun> {
        let Opened {
            machine,
            mut call,
            mut to,
            lines,
        } = self;
        let mut heard = Heard {
            said: Said {
                lines,
                patience: machine.opens,
                silent: machine.silent,
            },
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
                    has_begun: false,
                    ending: None,
                    told: VecDeque::new(),
                })
                .collect(),
        };
        let begun = format!("{BEGUN}{}", job.commit);
        // A machine that is closed ends the call before it read all, and says so by its silence. The input stays open while the
        // job runs, since its end stops the job.
        let mut went = Ok(());
        let mut goes = |bytes: &[u8]| {
            if went.is_ok() {
                went = to.write_all(bytes).and_then(|()| to.flush());
            }
        };
        let order = Order {
            repo: job.repo.clone(),
            branch: job.branch.clone(),
            asks,
        };
        goes(&order.said()?);
        let begins = match heard.answer(&call, waits)? {
            Answer::Lacks => return Err(Unrun::Lacks),
            Answer::Begins => Ok(()),
            Answer::Holds(held) => {
                let pack = files.pack(held.as_ref())?;
                goes(format!("{} {}\n", pack.tree, pack.bytes.len()).as_bytes());
                goes(&pack.bytes);
                heard.begins(&call, waits)
            }
        };
        let ends = begins.and_then(|()| {
            let came = heard.comes(&mut call, &begun);
            heard.ends(came)
        });
        if let Err(error) = to.end() {
            tracing::debug!(%error, "co run: a call ended before its input");
        }
        ends.map_err(|stays| {
            Unrun::Stays(match went {
                Ok(()) => stays,
                Err(error) => stays.without_files(&error),
            })
        })
    }
}

/// What the program of a machine says to an order.
enum Answer {
    /// It is not there.
    Lacks,
    /// It takes the files, and has those of this tree already.
    Holds(Option<Sha>),
    /// It needs none.
    Begins,
}

/// How a call came to its end; neither for one that was lost.
#[derive(Clone, Copy, Default)]
struct CameTo {
    code: Option<i32>,
    limit: Option<Limit>,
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

    /// Has whoever listens at the door bring the program there, and waits until it stands.
    fn installs(&self) -> Result<(), Stays> {
        let Reach::Door(socket, co) = self else {
            return Err(Stays::here(
                "the other machine lacks this version of co, which the daemon brings there",
            ));
        };
        let asked = Reach::knock(socket).and_then(|mut stream| {
            AtDoor::Installs(co.clone()).goes_to(&mut stream)?;
            Ok(Side::of(stream))
        });
        let mut said = asked.map_err(|error| self.unstarted(&error))?;
        let (mut why, code) = (String::new(), said.code());
        // No time is over for it: the door closes with whoever listens there.
        let read = said.read_to_string(&mut why);
        let code = *code.lock().whole();
        match (read, code) {
            (Ok(_), Some(0)) => Ok(()),
            (Ok(_), Some(_)) => Err(Stays::Here(why)),
            (Ok(_), None) => Err(Machine::closed()),
            (Err(error), _) => Err(self.unstarted(&error)),
        }
    }

    /// Why a call that `error` stopped sends the run elsewhere: a door that is shut opens again.
    fn unstarted(&self, error: &io::Error) -> Stays {
        let why = format!("the call does not start: {error}");
        match self {
            Reach::Program(_) => Stays::Here(why),
            Reach::Door(..) => Stays::Shut(why),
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
            Reach::Door(socket, co) => {
                let mut stream = Reach::knock(socket)?;
                AtDoor::Runs(co.clone()).goes_to(&mut stream)?;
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
                // Its input is closed by now, at which it ends by itself and takes its files away.
                let _ = Exited::watch(child).within(ENDS);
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

impl<'a> Waits<'a> {
    /// The one at `path`; none where it is not written.
    fn at(path: &'a Path) -> Option<Waits<'a>> {
        fs::write(path, "").is_ok().then_some(Waits(path))
    }
}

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
    said: Said,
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
            if stands.is_none() {
                stands = Waits::at(waits);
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

    /// What the program there says to the order.
    fn answer(&mut self, call: &Call, waits: &Path) -> Result<Answer, Stays> {
        let line = self.place(waits).ok_or_else(|| call.closed())?;
        match (line.as_str(), line.strip_prefix(HOLDS)) {
            (LACKS, _) => Ok(Answer::Lacks),
            (BEGINS, _) => Ok(Answer::Begins),
            (_, Some(held)) => Ok(Answer::Holds(held.parse().ok())),
            _ => Err(Machine::untaken(&line)),
        }
    }

    /// Waits until the program there has the files and begins the command.
    fn begins(&mut self, call: &Call, waits: &Path) -> Result<(), Stays> {
        loop {
            let line = self.place(waits).ok_or_else(|| call.closed())?;
            if line == BEGINS {
                return Ok(());
            }
            let taken = TAKEN
                .captures(&line)
                .ok_or_else(|| Machine::untaken(&line))?;
            self.say(&format!(
                "away: its folder there took {} ms, its files {} ms",
                &taken["folder"], &taken["files"]
            ));
        }
    }

    /// Reads what a job says that the program there began, up to its end, which the call's own code tells: the job can print
    /// none.
    fn comes(&mut self, call: &mut Call, begun: &str) -> CameTo {
        if self.each.is_none() {
            self.say(begun);
        }
        loop {
            match self.said.next() {
                Ok(line) => self.keeps(&line, begun),
                Err(RecvTimeoutError::Disconnected) => break,
                Err(RecvTimeoutError::Timeout) => return CameTo::default(),
            }
        }
        let limited = |limit| CameTo {
            limit: Some(limit),
            code: None,
        };
        let code = call.code().and_then(|code| u8::try_from(code).ok());
        match code.map_or(Fate::Lost, Fate::from) {
            Fate::OverMemory => limited(Limit::Memory),
            Fate::OverTime => limited(Limit::Time),
            Fate::Lost => CameTo::default(),
            Fate::Ended(code) => CameTo {
                code: Some(code.into()),
                limit: None,
            },
        }
    }

    /// The end of each part of a job that `came` to its end.
    fn ends(mut self, came: CameTo) -> Result<Vec<Result<Ended, Stays>>, Stays> {
        let CameTo { code: ended, limit } = came;
        self.log_ends();
        if let Some(limit) = limit {
            let is_one = self.each.is_none();
            let told = self.parts.into_iter().map(|part| match part.ending {
                Some(end) => part.told(end.code, Some(end.took)),
                None if is_one || part.has_begun => Err(Stays::Cut(limit)),
                None => Err(Stays::Here(format!(
                    "it was not reached: a command before it was {limit}"
                ))),
            });
            return Ok(told.collect());
        }
        let code = ended.ok_or_else(|| self.lost())?;
        if self.each.is_none() {
            let told = self.parts.into_iter().map(|part| part.told(code, None));
            return Ok(told.collect());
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
        Ok(told.collect())
    }
}

impl Heeded<'_> {
    /// Puts what a reader gets of `line` into the log, and counts its tests.
    fn keeps(&mut self, line: &str) {
        for line in self.offers.read(line) {
            self.tests.line(&line);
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
