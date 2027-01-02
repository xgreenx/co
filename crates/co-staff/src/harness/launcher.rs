//! A harness member's launcher, `co harness run <member>`: between turns it asks the daemon for the member's unread
//! messages and runs the member's vendor CLI once per summon naming them by id, each run resuming the member's
//! conversation.
//!
//! Every event (a line the CLI prints, its exit, a ring, a signal) goes through one channel and is handled on the
//! thread that runs [`Launcher::run`], so the launcher's state has one writer. Its record alone has a second one, the
//! program that notes a start of its own in it.

use std::{
    collections::{
        BTreeSet,
        VecDeque,
    },
    fs,
    io::{
        self,
        BufRead,
        BufReader,
        Read,
        Write,
    },
    os::unix::{
        fs::PermissionsExt as _,
        net::UnixListener,
    },
    path::{
        Path,
        PathBuf,
    },
    process::{
        ChildStdin,
        ExitStatus,
        Stdio,
    },
    sync::{
        Arc,
        atomic::{
            AtomicBool,
            Ordering,
        },
        mpsc::{
            self,
            Receiver,
            Sender,
        },
    },
    thread::{
        self,
        JoinHandle,
    },
    time::{
        Duration,
        Instant,
    },
};

use co_adapters::{
    Adapter,
    AdapterError,
    Card,
    Conversation,
    Counted,
    Ended,
    Guarding,
    Heard,
    Output,
    Turn,
    program::STATE,
    usage::{
        USAGE_WITHIN,
        UsageRead,
    },
};
use co_core::{
    CliTokens,
    CompanySession,
    CopyFiles as _,
    LauncherRecord,
    LeadsGroup as _,
    MemberName,
    Pid,
    ProcessStart,
    SharedRecord,
    StartsAlone as _,
    Uncopied,
    company::LAUNCHD_PREFIX,
    daemon::Unanswered,
};
use co_messages::{
    envelope::MessageId,
    unaccepted::Unaccepted,
};
use co_session::summon::Summon;
use co_sys::{
    FileLock,
    NewSession,
    OwnFolder as _,
    PlainFolder,
};
use co_usage::TurnLine;
use jiff::Timestamp;
use rustix::{
    io::Errno,
    process::{
        Pid as RawPid,
        Signal,
        kill_process_group,
    },
};
use thiserror::Error;

use crate::{
    doorbell::Doorbell,
    harness::{
        guard::{
            CHECK_REST,
            Guard,
            ServiceCheck,
        },
        tokens::Tally as _,
    },
};

/// The lock a launcher holds in its folder while it runs.
const LOCK: &str = "lock";
/// The lock in its folder that is held while the member's CLI runs, by the launcher or by a person's start of it: each renews
/// its sign-in, and two at once would spoil it.
pub const SEAT: &str = "program";

/// How long a turn's start waits for a serving CLI's ports to open before the check faults. The service listens
/// within a fraction of a second; a turn whose ports have not all opened within this, while the process runs on, is
/// a fault.
const GUARD_WINDOW: Duration = Duration::from_secs(15);

/// How long the plan's limits the launcher read stay fresh: a turn that ends later reads them again. The launcher
/// reads them at its start and after each turn; between reads the board counts a window whose reset passed as reset.
const LIMITS_FRESH: Duration = Duration::from_secs(5 * 60);
/// The most of a ring's line the launcher reads.
const RING_MAX: u64 = 4096;
/// How long a ring's connection is read.
const RING_READ: Duration = Duration::from_secs(5);
/// The longest the loop waits for an event with nothing due: the launcher holds a sender of its own channel, so
/// none ends the wait but an event.
const IDLE: Duration = Duration::from_secs(24 * 60 * 60);

/// How long the launcher waits on the CLI and between summons.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Timing {
    /// The wait before the next summon after a failed one; each further failure doubles it, up to `backoff_max`.
    pub backoff_first: Duration,
    /// The longest wait after a failed summon.
    pub backoff_max: Duration,
    /// The window in which failed summons count toward a crash loop.
    pub crash_window: Duration,
    /// That many failed summons within the window, with none done between, halt the member.
    pub crash_ends: usize,
    /// The longest a summon's process may print nothing before the launcher stops it.
    pub turn_quiet: Duration,
    /// The wait after the plan's usage limit refused a turn and named no time it lifts; each further refusal doubles
    /// it, up to `limit_max`.
    pub limit_first: Duration,
    /// The longest wait after a usage limit's refusal.
    pub limit_max: Duration,
    /// How long a stopped process has after its SIGTERM before its process group gets a SIGKILL.
    pub stop: Duration,
}

impl Timing {
    /// The launcher's timing under launchd.
    pub const LAUNCHD: Timing = Timing {
        backoff_first: Duration::from_secs(5),
        backoff_max: Duration::from_secs(300),
        crash_window: Duration::from_secs(3600),
        crash_ends: 5,
        turn_quiet: Duration::from_secs(3600),
        limit_first: Duration::from_secs(30),
        limit_max: Duration::from_secs(600),
        stop: Duration::from_secs(10),
    };
}

/// The member's unread messages a summon may name, as the daemon answers the member's `msg.prompt`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Unread {
    /// None prompts now, or a hold keeps the member from its mail.
    Nothing,
    /// Ask again after this.
    After(Duration),
    /// These prompt, oldest first.
    Ids(Vec<MessageId>),
}

/// What the launcher asks of the company's daemon, as the member: the launcher is the member's process, named by
/// the launcher root ([`co_core::LauncherRoots`]).
pub trait Mail {
    /// The member's unread messages a summon names, recorded as delivered to its session.
    fn unread(&self) -> Result<Unread, Unanswered>;

    /// Tells the managers `text`, as a notice from the member.
    fn tell_managers(&self, text: &str) -> Result<(), Unanswered>;
}

/// A member's launcher before it holds its lock.
pub struct Launch<'m> {
    /// The member.
    pub member: MemberName,
    /// Its session, whose ring socket the launcher listens on.
    pub session: CompanySession,
    /// What it keeps in its folder, `~/.cache/co-harness/<member>`; the adapter's program notes its starts there.
    pub record: Arc<SharedRecord>,
    /// Where sessions listen for rings.
    pub doorbell: &'m Doorbell,
    /// What the member reads first.
    pub card: Card,
    /// The skill folders copied into the CLI's skills folder before each summon.
    pub skills: Vec<PathBuf>,
    /// The `co` command a summon names.
    pub co: String,
    /// The link to the co build that runs, `bin/co-current`: once it names another build, the launcher exits 0
    /// between turns, for launchd to start the new one.
    pub build: Option<PathBuf>,
    /// The member's vendor CLI.
    pub adapter: Box<dyn Adapter>,
    /// Finds and asks the CLI's service ports, for a CLI that serves on this machine; [`Lsof`](guard::Lsof) on this
    /// machine, a stand-in in a test.
    pub check: Arc<dyn ServiceCheck>,
    /// The daemon, asked as the member.
    pub mail: &'m dyn Mail,
    /// How long it waits.
    pub timing: Timing,
}

/// Why a launcher does not run.
#[derive(Debug, Error)]
pub enum LaunchError {
    /// Another launcher holds the member's lock.
    #[error("another launcher holds {0}")]
    Held(PathBuf),
    /// The member's ring socket did not open.
    #[error("the ring socket of {session}: {source}")]
    Ring {
        /// The member's session.
        session: CompanySession,
        /// Why.
        source: io::Error,
    },
    /// A folder or file the launcher keeps did not write.
    #[error("{path}: {source}")]
    Io {
        /// The folder or file.
        path: PathBuf,
        /// Why.
        source: io::Error,
    },
}

impl LaunchError {
    fn io(path: &Path) -> impl FnOnce(io::Error) -> LaunchError {
        let path = path.to_owned();
        move |source| LaunchError::Io { path, source }
    }
}

/// How a launcher ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Exit {
    /// The co build moved between turns: launchd starts the new one.
    Reload,
    /// A signal stopped it.
    Signal(i32),
}

/// What reaches the launcher's loop.
enum Event {
    /// A line the process of summon `.0` printed on `.1`.
    Line(u64, Output, String),
    /// The process of summon `.0` exited.
    Exited(u64, io::Result<ExitStatus>),
    /// A ring on the member's socket.
    Ring,
    /// A signal asks the launcher to stop.
    Stop(i32),
    /// The read of the plan's usage ended.
    Usage(Result<UsageRead, AdapterError>),
    /// The check of the service of summon `.0`'s process ended, for a CLI that serves on this machine.
    TurnGuard(u64, Guard),
    /// The same of the usage read's process. It comes before that read's [`Event::Usage`].
    UsageGuard(Guard),
    /// Nobody else runs the member's CLI any more: the lock that says so, or why it did not open.
    Seat(io::Result<FileLock>),
}

/// Stops a running launcher, from another thread or a signal's handler.
#[derive(Clone)]
pub struct Stopper(Sender<Event>);

impl Stopper {
    /// Stops the launcher as `signal` would.
    pub fn stop(&self, signal: i32) {
        drop(self.0.send(Event::Stop(signal)));
    }
}

/// A summon's process while it runs.
struct Running {
    run: u64,
    pid: i32,
    /// When it last printed, or started.
    heard: Instant,
    /// The messages its summon named.
    asked: Vec<MessageId>,
    /// What its stdin reads, until the check of its service lets it in.
    prompt: Option<Prompt>,
    /// How its turn ended, once a line said so.
    ended: Option<Ended>,
    /// What its turn used so far, once a line counted some.
    spent: Option<CliTokens>,
    /// A line said the conversation it resumed is gone.
    lost: bool,
    /// A line said the CLI holds no sign-in.
    signed_out: bool,
    /// The launcher stopped it: its exit counts toward no crash loop.
    stopped: bool,
    /// The same, for the check of its service.
    stopping: Arc<AtomicBool>,
}

/// A summon's prompt on its way to the process.
struct Prompt {
    input: ChildStdin,
    text: Vec<u8>,
}

impl Prompt {
    /// Writes it on a thread of its own, and closes the process's stdin behind it.
    fn feed(self) {
        let Prompt { mut input, text } = self;
        thread::spawn(move || drop(input.write_all(&text)));
    }
}

/// The process whose service is checked.
enum Checked {
    /// A turn's.
    Turn {
        /// As it started; none where it had ended by then.
        start: Option<ProcessStart>,
        /// The launcher stops it: the ports that it closes from then on are no fault.
        stopped: Arc<AtomicBool>,
    },
    /// A usage read's, which the CLI's program notes in the record. No other start is noted there until the check ended, since
    /// the read's end waits for it.
    Read {
        /// Where it is noted.
        record: Arc<SharedRecord>,
        /// Whether the read still runs.
        running: Arc<AtomicBool>,
    },
}

impl Checked {
    /// The process; none while it does not show.
    fn process(&self) -> Option<ProcessStart> {
        match self {
            Checked::Turn { start, .. } => start.clone(),
            Checked::Read { record, .. } => {
                record.now().harness.filter(ProcessStart::runs)
            }
        }
    }

    /// Whether it runs on, or may still show.
    fn runs(&self) -> bool {
        match self {
            Checked::Turn { start, stopped } => {
                !stopped.load(Ordering::Acquire)
                    && start.as_ref().is_some_and(ProcessStart::runs)
            }
            Checked::Read { running, .. } => running.load(Ordering::Acquire),
        }
    }
}

/// Why a summon failed.
enum Why {
    /// The CLI's status said that it holds no sign-in: what the owner does then.
    SignedOut(String),
    /// It broke, or gave no answer.
    Broke(String),
}

/// A failed summon, as a crash loop counts it.
struct Failure {
    at: Instant,
    /// The CLI's status said that it holds no sign-in.
    signed_out: bool,
}

/// A wait for the end of a start that is not the launcher's.
struct Waiting {
    since: Instant,
    /// The managers heard of it.
    told: bool,
}

/// A member's launcher holding its lock, its record and its ring socket.
pub struct Launcher<'m> {
    launch: Launch<'m>,
    /// The member's lock, held until the launcher ends: while it is, no second launcher of the member opens.
    lock: FileLock,
    socket: Option<PathBuf>,
    events: Receiver<Event>,
    sender: Sender<Event>,
    built: Option<PathBuf>,
    running: Option<Running>,
    runs: u64,
    /// When the launcher asks the daemon for the member's unread messages next.
    ask: Option<Instant>,
    backoff: Duration,
    limit: Duration,
    failures: VecDeque<Failure>,
    /// How many summons since the last done turn the CLI refused for a sign-in that its status doesn't miss.
    refused: usize,
    halted: bool,
    /// A signal heard while the loop waited on a stopping process.
    signal: Option<i32>,
    /// The messages a summon named whose turn did not fail: no later summon names them again.
    summoned: BTreeSet<MessageId>,
    /// A read of the plan's usage runs; no summon starts beside it, as both use the member's sign-in, which the CLI
    /// may refresh.
    reading: bool,
    /// The lock of the member's CLI, from before it starts until nothing of it runs.
    seat: Option<FileLock>,
    /// Somebody else runs the member's CLI, and a thread waits for its end.
    waiting: Option<Waiting>,
    /// The CLI's usage answer was logged: once per launcher, so a change of the vendor's shape shows.
    answered: bool,
}

impl<'m> Launch<'m> {
    /// Takes the member's lock, stops a process a former launcher left, records this launcher and listens for rings.
    pub fn open(self) -> Result<Launcher<'m>, LaunchError> {
        let lock = self.lock()?;
        self.record()?;
        let listener =
            self.doorbell
                .listen(&self.session)
                .map_err(|source| LaunchError::Ring {
                    session: self.session.clone(),
                    source,
                })?;
        let socket = listener
            .local_addr()
            .ok()
            .and_then(|address| address.as_pathname().map(Path::to_owned));
        let (sender, events) = mpsc::channel();
        let rings = Sink(sender.clone());
        thread::spawn(move || rings.rings(&listener));
        let built = self
            .build
            .as_deref()
            .and_then(|link| fs::read_link(link).ok());
        let timing = self.timing;
        Ok(Launcher {
            launch: self,
            lock,
            socket,
            events,
            sender,
            built,
            running: None,
            runs: 0,
            ask: Some(Instant::now()),
            backoff: timing.backoff_first,
            limit: timing.limit_first,
            failures: VecDeque::new(),
            refused: 0,
            halted: false,
            signal: None,
            summoned: BTreeSet::new(),
            reading: false,
            seat: None,
            waiting: None,
            answered: false,
        })
    }

    /// The launcher's folder.
    fn folder(&self) -> &Path {
        self.record.folder()
    }

    /// The folder `below` the launcher's own, each missing part made, the launcher's own too. A link in the place of one is
    /// refused.
    fn made(&self, below: &Path) -> io::Result<PlainFolder> {
        let launchers = self.folder().parent().unwrap_or(self.folder());
        let path = self.folder().join(below);
        let below = path.strip_prefix(launchers).map_err(io::Error::other)?;
        PlainFolder::made_below(launchers, below)
    }

    /// Makes the launcher's folder, for this user alone, and takes the member's lock in it.
    fn lock(&self) -> Result<FileLock, LaunchError> {
        let folder = self.folder();
        let made = || -> io::Result<()> {
            folder.parent().unwrap_or(folder).make_own()?;
            self.made(Path::new(""))?.close_to_others()
        };
        made()
            .map_err(PlainFolder::explained)
            .map_err(LaunchError::io(folder))?;
        let path = folder.join(LOCK);
        let lock = FileLock::try_open(&path).map_err(LaunchError::io(&path))?;
        lock.ok_or(LaunchError::Held(path))
    }

    /// Records this process as the member's launcher, with no CLI running: one a former launcher left is stopped.
    /// Refused where the record does not read: it may name one that still runs.
    fn record(&self) -> Result<(), LaunchError> {
        let file = self.folder().join(LauncherRecord::FILE);
        let opened = self.record.open(|record| {
            if let Some(left) = record.harness.take().filter(ProcessStart::runs) {
                Group(left.pid.0).signal(Signal::KILL);
                tracing::warn!(
                    member = %self.member,
                    pid = left.pid.0,
                    "co_staff::harness::launcher::Launch::record: stopped the CLI a former launcher left"
                );
            }
            record.launcher = Pid::own().read().map(|proc| proc.start());
            record.busy = false;
        });
        opened.map_err(LaunchError::io(&file))
    }

    /// Makes the way to the CLI's home, and to what the CLI keeps beside it, through no link.
    fn homes(&self) -> Result<(), SetupError> {
        self.made(Path::new(STATE))
            .map_err(PlainFolder::explained)
            .map_err(SetupError::io(&self.folder().join(STATE)))?;
        Ok(self.adapter.keep_home()?)
    }

    /// The bytes and the mode of the file `below` the folder `source` of a skill, opened through no link.
    fn copied(source: &Path, below: &Path) -> io::Result<(Vec<u8>, u32)> {
        let (folder, name) = below.parent().zip(below.file_name()).ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "a file needs a name")
        })?;
        let file = PlainFolder::below(source, folder)?.open_plain(name)?;
        let mut file = file.ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "it is no plain file")
        })?;
        let mode = file.metadata()?.permissions().mode();
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)?;
        Ok((bytes, mode))
    }

    /// Writes the file `below` the launcher's folder whole, with `mode`. A link in the place of the launcher's folder, of one
    /// on the way or of the file is refused, and nothing is written through one that takes such a place meanwhile.
    fn write(&self, below: &Path, bytes: &[u8], mode: u32) -> Result<(), SetupError> {
        let path = self.folder().join(below);
        let written = || -> io::Result<()> {
            let (folder, name) =
                below.parent().zip(below.file_name()).ok_or_else(|| {
                    io::Error::new(io::ErrorKind::InvalidInput, "a file needs a name")
                })?;
            self.made(folder)?.write_plain(name, bytes, mode)
        };
        written()
            .map_err(PlainFolder::explained)
            .map_err(SetupError::io(&path))
    }
}

/// What a thread beside the launcher's loop sends it.
struct Sink(Sender<Event>);

impl Sink {
    /// Turns each connection to the member's socket into a ring, once its line is read or its read timed out. An accept
    /// that failed is a ring too: macOS drops the connection it was for.
    fn rings(self, listener: &UnixListener) {
        for connection in listener.incoming() {
            match connection {
                Ok(connection) => {
                    drop(connection.set_read_timeout(Some(RING_READ)));
                    drop(connection.take(RING_MAX).read_to_end(&mut Vec::new()));
                }
                Err(error) => {
                    if let Err(error) = Unaccepted::outlast(error) {
                        tracing::error!(%error, "co_staff::harness::launcher::Sink::rings: no ring is heard any more");
                        return;
                    }
                }
            }
            if self.0.send(Event::Ring).is_err() {
                return;
            }
        }
    }

    /// Sends each line the process of summon `run` printed on `from`, until `stream` ends or a line does not read.
    fn lines(self, run: u64, from: Output, stream: impl Read) {
        for line in BufReader::new(stream).lines() {
            let Ok(line) = line else { return };
            if self.0.send(Event::Line(run, from, line)).is_err() {
                return;
            }
        }
    }
}

/// The process group a summon's process leads: it runs in a session of its own.
#[derive(Clone, Copy)]
struct Group(i32);

impl Group {
    /// Sends `signal` to the group; a group that already ended is no error.
    fn signal(self, signal: Signal) {
        let Some(group) = RawPid::from_raw(self.0) else {
            return
        };
        if signal == Signal::KILL {
            return group.kill_group();
        }
        match kill_process_group(group, signal) {
            Ok(()) | Err(Errno::SRCH) => {}
            Err(error) => tracing::warn!(
                pid = self.0,
                %error,
                "co_staff::harness::launcher::Group::signal: the signal was not sent"
            ),
        }
    }
}

impl Launcher<'_> {
    /// What stops this launcher from another thread or a signal's handler.
    pub fn stopper(&self) -> Stopper {
        Stopper(self.sender.clone())
    }

    /// Runs the member until a signal stops it or the co build moves between turns; a running process is stopped and
    /// the record cleared either way.
    pub fn run(mut self) -> Exit {
        match self.seated() {
            Ok(true) => self.read_usage(),
            Ok(false) => {}
            Err(error) => tracing::warn!(
                member = %self.launch.member,
                %error,
                "co_staff::harness::launcher::Launcher::run: the lock of the CLI did not open, so its usage is not read"
            ),
        }
        let exit = self.serve();
        self.stop_turn();
        self.end_read();
        self.launch.record.change(|record| record.launcher = None);
        if let Some(socket) = &self.socket {
            drop(fs::remove_file(socket));
        }
        drop(self.lock);
        exit
    }

    fn serve(&mut self) -> Exit {
        loop {
            if let Some(signal) = self.signal {
                return Exit::Signal(signal);
            }
            let now = Instant::now();
            let idle = self.running.is_none() && !self.reading;
            if idle && self.waiting.is_none() && self.ask.is_some_and(|at| at <= now) {
                if self.moved() {
                    return Exit::Reload;
                }
                self.summon();
                continue;
            }
            if idle {
                self.seat = None;
            }
            if let Some(waiting) = &mut self.waiting
                && !waiting.told
                && waiting.since + self.launch.timing.turn_quiet <= now
            {
                waiting.told = true;
                self.tell_of_the_wait();
                continue;
            }
            if let Some(running) = &self.running
                && running.heard + self.launch.timing.turn_quiet <= now
            {
                tracing::warn!(
                    member = %self.launch.member,
                    quiet = ?self.launch.timing.turn_quiet,
                    "co_staff::harness::launcher::Launcher::serve: the summon's process printed nothing; stopping it"
                );
                self.stop_turn();
                continue;
            }
            let Some(event) = self.next_event(self.next_wake()) else {
                continue;
            };
            if let Some(exit) = self.on(event) {
                return exit;
            }
        }
    }

    /// The soonest moment the loop has work without an event: the next ask while no process or usage read runs, else
    /// the running process's quiet limit, or that of a wait for somebody else's start.
    fn next_wake(&self) -> Option<Instant> {
        match &self.running {
            Some(running) => Some(running.heard + self.launch.timing.turn_quiet),
            None if self.reading => None,
            None => match &self.waiting {
                Some(waiting) => {
                    (!waiting.told).then(|| waiting.since + self.launch.timing.turn_quiet)
                }
                None => self.ask,
            },
        }
    }

    /// The next event, or none once `until` passed first.
    fn next_event(&self, until: Option<Instant>) -> Option<Event> {
        let wait = until.map_or(IDLE, |at| at.saturating_duration_since(Instant::now()));
        self.events.recv_timeout(wait).ok()
    }

    fn on(&mut self, event: Event) -> Option<Exit> {
        match event {
            Event::Stop(signal) => return Some(Exit::Signal(signal)),
            Event::Ring => {
                if !self.halted && self.ask.is_none() {
                    self.ask = Some(Instant::now());
                }
            }
            Event::Line(run, from, line) if self.current(run) => self.line(from, &line),
            Event::Exited(run, status) if self.current(run) => {
                self.exited(status);
                if self.moved() {
                    return Some(Exit::Reload);
                }
            }
            Event::TurnGuard(run, guard) if self.current(run) => self.turn_guarded(guard),
            Event::Line(..) | Event::Exited(..) | Event::TurnGuard(..) => {}
            Event::Usage(read) => self.read(read),
            Event::UsageGuard(guard) => self.usage_guarded(guard),
            Event::Seat(seat) => self.sit(seat),
        }
        None
    }

    /// Whether the launcher holds the lock of the member's CLI; where somebody else does, its end comes as an event.
    fn seated(&mut self) -> io::Result<bool> {
        if self.seat.is_some() {
            return Ok(true);
        }
        let path = self.launch.folder().join(SEAT);
        self.seat = FileLock::try_open(&path)?;
        if self.seat.is_some() {
            return Ok(true);
        }
        tracing::info!(
            member = %self.launch.member,
            "co_staff::harness::launcher::Launcher::seated: a person runs the member's CLI; its end is awaited"
        );
        self.waiting = Some(Waiting {
            since: Instant::now(),
            told: false,
        });
        let sender = self.sender.clone();
        thread::spawn(move || drop(sender.send(Event::Seat(FileLock::open(&path)))));
        Ok(false)
    }

    /// Tells the managers that the member rests behind a start that does not end: what that one left running holds the lock too.
    fn tell_of_the_wait(&self) {
        let seat = self.launch.folder().join(SEAT);
        self.tell(&format!(
            "launcher for {}: it has not summoned the member for {:?}, since another start of its program holds {seat}. \
             `lsof '{seat}'` names the process; once that ended, the summons go on by themselves.",
            self.launch.member,
            self.launch.timing.turn_quiet,
            seat = seat.display()
        ));
    }

    /// Goes on once a person's start of the CLI ended.
    fn sit(&mut self, seat: io::Result<FileLock>) {
        self.waiting = None;
        match seat {
            Ok(seat) => {
                self.seat = Some(seat);
                self.read_usage();
            }
            Err(error) => {
                self.failed(Why::Broke(format!("the lock of its CLI: {error}")))
            }
        }
    }

    fn current(&self, run: u64) -> bool {
        self.running
            .as_ref()
            .is_some_and(|running| running.run == run)
    }

    fn line(&mut self, from: Output, line: &str) {
        if let Some(running) = &mut self.running {
            running.heard = Instant::now();
        }
        if from == Output::Stderr {
            tracing::info!(
                member = %self.launch.member,
                %line,
                "co_staff::harness::launcher::Launcher::line: the CLI's stderr"
            );
        }
        if from == Output::Stdout
            && let Some(counted) = self.launch.adapter.counted(line)
        {
            self.count(counted);
        }
        match self.launch.adapter.heard(from, line) {
            None => {}
            Some(Heard::Started(conversation)) => self.keep(conversation),
            Some(Heard::Lost) => {
                tracing::warn!(
                    member = %self.launch.member,
                    conversation = %self.launch.record.now().conversation,
                    "co_staff::harness::launcher::Launcher::line: the conversation is gone; the next summon starts anew"
                );
                self.launch
                    .record
                    .change(|record| record.conversation.clear());
                if let Some(running) = &mut self.running {
                    running.lost = true;
                }
            }
            Some(Heard::Ended(ended)) => self.end(ended),
            Some(Heard::Finished(conversation)) => {
                self.keep(conversation);
                self.end(Ended::Done);
            }
            Some(Heard::SignedOut) => {
                if let Some(running) = &mut self.running {
                    running.signed_out = true;
                }
            }
            Some(Heard::Unread(line)) => tracing::warn!(
                member = %self.launch.member,
                %line,
                "co_staff::harness::launcher::Launcher::line: a line the adapter does not read"
            ),
        }
    }

    /// Adds what a line counted to the running turn. A count of the whole conversation adds what it grew by since the
    /// turn before.
    fn count(&mut self, counted: Counted) {
        let more = match counted {
            Counted::Call(call) => call,
            Counted::Conversation(all) => {
                let before = self
                    .launch
                    .record
                    .change(|record| record.counted.replace(all));
                let Some(more) = before.and_then(|before| all.since(before)) else {
                    tracing::warn!(
                        member = %self.launch.member,
                        "co_staff::harness::launcher::Launcher::count: nothing says what the conversation had used before \
                         this turn; its tokens are not known"
                    );
                    return;
                };
                more
            }
        };
        if let Some(running) = &mut self.running {
            running.spent = Some(running.spent.unwrap_or_default().plus(more));
        }
    }

    /// Writes down what a turn that is over used, for the tally of the company's tokens.
    fn spend(&self, running: &Running) {
        let Some(tokens) = running.spent else { return };
        let turn = TurnLine {
            at: Timestamp::now(),
            model: self.launch.adapter.model().to_owned(),
            asked: running.asked.iter().map(MessageId::to_string).collect(),
            tokens,
        };
        if let Err(error) = turn.add_to(self.launch.folder()) {
            tracing::warn!(
                member = %self.launch.member,
                %error,
                "co_staff::harness::launcher::Launcher::spend: the turn's tokens were not written"
            );
        }
    }

    /// Records the conversation the CLI named: the next summon resumes it.
    fn keep(&mut self, conversation: Conversation) {
        self.launch
            .record
            .change(|record| record.conversation = conversation.0);
    }

    /// Notes how the running summon's turn ended, for its exit to act on.
    fn end(&mut self, ended: Ended) {
        if let Some(running) = &mut self.running {
            running.ended = Some(ended);
        }
    }

    /// Asks the daemon for the member's unread messages and runs a summon naming those no earlier summon named.
    fn summon(&mut self) {
        self.ask = None;
        if self.halted {
            return;
        }
        let ids = match self.launch.mail.unread() {
            Ok(Unread::Nothing) => return,
            Ok(Unread::After(wait)) => {
                self.ask = Some(Instant::now() + wait);
                return;
            }
            Ok(Unread::Ids(ids)) => ids,
            Err(unanswered) => {
                tracing::warn!(
                    member = %self.launch.member,
                    %unanswered,
                    "co_staff::harness::launcher::Launcher::summon: the daemon did not answer; asking again later"
                );
                self.ask = Some(Instant::now() + self.launch.timing.backoff_first);
                return;
            }
        };
        let fresh: Vec<MessageId> = ids
            .into_iter()
            .filter(|id| !self.summoned.contains(id))
            .collect();
        if fresh.is_empty() {
            return;
        }
        match self.seated() {
            Ok(true) => {}
            Ok(false) => {
                self.ask = Some(Instant::now());
                return;
            }
            Err(error) => {
                return self.failed(Why::Broke(format!("the lock of its CLI: {error}")));
            }
        }
        let shown: Vec<String> = fresh.iter().map(MessageId::to_string).collect();
        let summon = Summon {
            ids: shown.iter().map(String::as_str).collect(),
            co: &self.launch.co,
        }
        .to_string();
        let binds = match self.launch.adapter.binds(&self.launch.card) {
            Ok(binds) => binds,
            Err(error) => return self.halt(&error.to_string()),
        };
        let was = self.launch.record.now().conversation;
        let (dropped, kept) = self.launch.record.change(|record| {
            let dropped = record.bind(&binds);
            if record.conversation.is_empty() {
                record.counted = Some(CliTokens::default());
            }
            (dropped, record.conversation.clone())
        });
        if dropped {
            tracing::warn!(
                member = %self.launch.member,
                conversation = %was,
                "co_staff::harness::launcher::Launcher::summon: what it began on changed; a new conversation starts"
            );
        }
        let home = self.launch.folder().join(STATE);
        let conversation = Some(kept).filter(|id| !id.is_empty()).map(Conversation);
        let turn = self.setup(&home).and_then(|()| {
            self.launch
                .adapter
                .turn(&self.launch.card, conversation.as_ref(), &summon)
                .map_err(SetupError::from)
        });
        match turn {
            Ok(turn) => self.start(turn, fresh),
            Err(SetupError::Adapter(error @ AdapterError::SignIn { .. })) => {
                self.failed(Why::SignedOut(error.to_string()))
            }
            Err(SetupError::Adapter(error @ AdapterError::Run { .. })) => {
                self.failed(Why::Broke(error.to_string()))
            }
            Err(error) => self.halt(&error.to_string()),
        }
    }

    /// Starts the summon's process, its stdin fed `turn.stdin` and closed, its stdout read line by line.
    fn start(&mut self, turn: Turn, asked: Vec<MessageId>) {
        let Turn { args, stdin } = turn;
        let adapter = &self.launch.adapter;
        let start = adapter
            .program()
            .start(adapter.vendor(), &args, &adapter.env());
        let start = match start {
            Ok(start) => start,
            Err(error) => return self.halt(&error.to_string()),
        };
        let spawned = start.command().and_then(|mut command| {
            command
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .new_session()
                .start_alone()
        });
        let mut child = match spawned {
            Ok(child) => child,
            Err(error) => {
                return self.failed(Why::Broke(format!("its CLI did not start: {error}")))
            }
        };
        let (Some(input), Some(output), Some(errors)) =
            (child.stdin.take(), child.stdout.take(), child.stderr.take())
        else {
            drop(child.kill());
            drop(child.wait());
            return self
                .failed(Why::Broke("its CLI started without its pipes".to_owned()));
        };
        self.runs += 1;
        let run = self.runs;
        let pid = child.id().cast_signed();
        // The output is read first, so the CLI writes freely while the service check runs before the prompt goes in.
        let lines = Sink(self.sender.clone());
        let out = thread::spawn(move || lines.lines(run, Output::Stdout, output));
        let lines = Sink(self.sender.clone());
        let err = thread::spawn(move || lines.lines(run, Output::Stderr, errors));
        let started = Pid(pid).read().map(|proc| proc.start());
        let conversation = self.launch.record.change(|record| {
            record.harness.clone_from(&started);
            record.busy = true;
            record.conversation.clone()
        });
        tracing::info!(
            member = %self.launch.member,
            pid,
            asked = asked.len(),
            %conversation,
            "co_staff::harness::launcher::Launcher::start: summoned the member"
        );
        self.summoned.extend(asked.iter().copied());
        // Before the prompt: where the CLI serves on this machine, every port it opened must refuse a call with no token.
        let prompt = Prompt { input, text: stdin };
        let stopped = Arc::new(AtomicBool::new(false));
        let (prompt, guarded) = match self.launch.adapter.guard() {
            Some(guard) => {
                let checked = Checked::Turn {
                    start: started,
                    stopped: Arc::clone(&stopped),
                };
                let told = move |guard| Event::TurnGuard(run, guard);
                (Some(prompt), Some(self.guarded(guard, checked, told)))
            }
            None => {
                prompt.feed();
                (None, None)
            }
        };
        let exits = self.sender.clone();
        // The exit reaches the loop after every line the process printed, its turn's end among them, and after what the check of
        // its service found.
        thread::spawn(move || {
            let status = child.wait();
            drop(out.join());
            drop(err.join());
            if let Some(guarded) = guarded {
                drop(guarded.join());
            }
            drop(exits.send(Event::Exited(run, status)));
        });
        self.running = Some(Running {
            run,
            pid,
            heard: Instant::now(),
            asked,
            prompt,
            ended: None,
            spent: None,
            lost: false,
            signed_out: false,
            stopped: false,
            stopping: stopped,
        });
    }

    /// Writes the adapter's files and the skills under the CLI's home, each skill's file with its own permissions.
    fn setup(&mut self, home: &Path) -> Result<(), SetupError> {
        self.launch.homes()?;
        let state = Path::new(STATE);
        for written in self.launch.adapter.setup(&self.launch.card, home)? {
            let text = written.text.as_bytes();
            self.launch.write(&state.join(&written.path), text, 0o644)?;
        }
        let skills = state.join(self.launch.adapter.skills());
        for source in &self.launch.skills {
            let Some(name) = source.file_name() else {
                continue
            };
            let to = skills.join(name);
            for file in source.plain_files(&[])? {
                let from = source.join(&file);
                let (bytes, mode) = Launch::copied(source, &file)
                    .map_err(PlainFolder::explained)
                    .map_err(SetupError::io(&from))?;
                self.launch.write(&to.join(&file), &bytes, mode)?;
            }
        }
        Ok(())
    }

    /// The summon's process exited: a done turn asks again at once, a usage limit after it lifts, and a failure after
    /// the backoff, unless it makes a crash loop.
    fn exited(&mut self, status: io::Result<ExitStatus>) {
        let Some(running) = self.running.take() else {
            return
        };
        self.launch.record.change(|record| {
            record.harness = None;
            record.busy = false;
        });
        self.spend(&running);
        if running.ended != Some(Ended::Done) {
            for id in &running.asked {
                self.summoned.remove(id);
            }
        }
        let now = Instant::now();
        let timing = self.launch.timing;
        if running.lost && !running.stopped {
            self.ask = Some(now);
            return;
        }
        if running.stopped {
            if !self.halted {
                self.ask = Some(now + self.backoff);
                self.backoff = (self.backoff * 2).min(timing.backoff_max);
            }
            return;
        }
        match (running.ended, running.signed_out) {
            (Some(Ended::Done), _) => {
                self.failures.clear();
                self.refused = 0;
                self.backoff = timing.backoff_first;
                self.limit = timing.limit_first;
                self.ask = Some(now);
                self.launch
                    .record
                    .change(|record| record.refused_until = None);
                self.read_usage();
            }
            (Some(Ended::Limited { error, refresh }), _) => {
                self.read_usage();
                tracing::warn!(
                    member = %self.launch.member,
                    %error,
                    ?refresh,
                    "co_staff::harness::launcher::Launcher::exited: the plan's usage limit refused the turn"
                );
                let lifts = refresh
                    .and_then(|refresh| {
                        Duration::try_from(refresh.duration_since(Timestamp::now())).ok()
                    })
                    .unwrap_or_default();
                let wait = self.limit.max(lifts);
                self.ask = Some(now + wait);
                let until = Timestamp::now().checked_add(wait).ok();
                self.launch
                    .record
                    .change(|record| record.refused_until = until);
                self.limit = (self.limit * 2).min(timing.limit_max);
            }
            (_, true) => self.signed_out(),
            (Some(Ended::Failed(error)), false) => {
                self.failed(Why::Broke(format!("its turn failed: {error}")))
            }
            (None, false) => self.failed(Why::Broke(format!(
                "its CLI exited ({status:?}) before its turn ended"
            ))),
        }
    }

    /// Starts a read of the plan's usage on a thread of its own, unless one runs or the last one is fresh.
    fn read_usage(&mut self) {
        let fresh = self
            .launch
            .record
            .now()
            .limits_at
            .and_then(|at| at.checked_add(LIMITS_FRESH).ok())
            .is_some_and(|stale| Timestamp::now() < stale);
        if self.reading || fresh {
            return;
        }
        if let Err(error) = self.launch.homes() {
            tracing::warn!(
                member = %self.launch.member,
                %error,
                "co_staff::harness::launcher::Launcher::read_usage: the CLI's home is not in its place"
            );
            return;
        }
        self.reading = true;
        let usage = self.launch.adapter.usage();
        let env = self.launch.adapter.env();
        let sender = self.sender.clone();
        // The usage read starts the CLI, which serves on this machine as a turn does; its ports get the same check
        // while the read runs. A read that ends before its ports show is `Gone` by `running`.
        let running = Arc::new(AtomicBool::new(true));
        let guarded = self.launch.adapter.guard().map(|guard| {
            let checked = Checked::Read {
                record: Arc::clone(&self.launch.record),
                running: Arc::clone(&running),
            };
            self.guarded(guard, checked, Event::UsageGuard)
        });
        thread::spawn(move || {
            let read = usage.read(&env);
            running.store(false, Ordering::Release);
            // What the check found goes ahead of the read's end, which lets the next summon start and the launcher end.
            if let Some(guarded) = guarded {
                drop(guarded.join());
            }
            drop(sender.send(Event::Usage(read)));
        });
    }

    /// Checks the service of `checked`, a turn's process or a usage read's, on a thread of its own: it waits for the process's
    /// ports and asks each without a token. What it found reaches the loop as the event that `told` makes of it.
    fn guarded(
        &self,
        guard: Guarding,
        checked: Checked,
        told: impl FnOnce(Guard) -> Event + Send + 'static,
    ) -> JoinHandle<()> {
        let check = Arc::clone(&self.launch.check);
        let sender = self.sender.clone();
        thread::spawn(move || {
            let outcome = Guard::of(
                guard.ports,
                GUARD_WINDOW,
                || match checked.process() {
                    Some(start) => check.ports(Pid(start.pid.0)),
                    None => Ok(Vec::new()),
                },
                || checked.runs(),
                |port| check.probe(port, &guard.ask),
            );
            drop(sender.send(told(outcome)));
        })
    }

    /// The check of the running turn's service ended: its prompt goes in where every port wanted a token, and a fault halts the
    /// member. A process that ended before its ports showed ran no command, and its exit is handled as a turn's end.
    fn turn_guarded(&mut self, guard: Guard) {
        match guard {
            Guard::Sound => {
                let running = self.running.as_mut();
                if let Some(prompt) = running.and_then(|running| running.prompt.take()) {
                    prompt.feed();
                }
            }
            Guard::Gone => {}
            Guard::Open(why) => self.unsound(&why),
        }
    }

    /// Halts the member, whose CLI's local service did not pass its check.
    fn unsound(&mut self, why: &str) {
        tracing::warn!(
            member = %self.launch.member,
            %why,
            "co_staff::harness::launcher::Launcher::unsound: the CLI's local service did not pass its check"
        );
        self.halt(&format!(
            "its program's local service did not pass its check: {why}"
        ));
    }

    /// A usage read whose service answered without a token ends that read's process at once and halts the member; a
    /// read that passed, or ended before its ports showed, leaves it be.
    fn usage_guarded(&mut self, guard: Guard) {
        let Guard::Open(why) = guard else {
            return;
        };
        if let Some(start) = self.launch.record.now().harness.filter(ProcessStart::runs) {
            Group(start.pid.0).signal(Signal::KILL);
        }
        self.unsound(&why);
    }

    /// Keeps the limits a usage read found in the record.
    fn read(&mut self, read: Result<UsageRead, AdapterError>) {
        self.reading = false;
        match read {
            Ok(UsageRead { limits, answer }) => {
                if !self.answered {
                    self.answered = true;
                    tracing::info!(
                        member = %self.launch.member,
                        %answer,
                        "co_staff::harness::launcher::Launcher::read: the CLI's usage answer"
                    );
                }
                self.launch.record.change(|record| {
                    record.limits = limits;
                    record.limits_at = Some(Timestamp::now());
                });
            }
            Err(error) => tracing::warn!(
                member = %self.launch.member,
                %error,
                "co_staff::harness::launcher::Launcher::read: the plan's usage did not read"
            ),
        }
    }

    /// Waits for a running usage read and what the check of its service found, so its CLI ends before the launcher does.
    fn end_read(&mut self) {
        let deadline = Instant::now() + USAGE_WITHIN + CHECK_REST;
        while self.reading {
            match self.next_event(Some(deadline)) {
                Some(Event::Usage(read)) => self.read(read),
                // A fault in the read still ends its process and halts, even as the launcher is ending.
                Some(Event::UsageGuard(guard)) => self.usage_guarded(guard),
                Some(_) => {}
                None => return,
            }
        }
    }

    /// Asks the CLI's status after it said at a summon that it holds no sign-in, as it does of one that stands when its
    /// check ran out of time. Only a status that says so too counts toward a halt.
    fn signed_out(&mut self) {
        let home = self.launch.folder().join(STATE);
        match self.launch.adapter.signed_in(&self.launch.card, &home) {
            Err(error @ AdapterError::SignIn { .. }) => {
                self.failed(Why::SignedOut(error.to_string()))
            }
            Err(error @ AdapterError::Locked { .. }) => self.halt(&error.to_string()),
            Ok(()) => self.refused("its own status says the sign-in stands"),
            Err(error) => {
                self.refused(&format!("its own status gave no answer: {error}"))
            }
        }
    }

    /// Summons the member again after the longest backoff. The managers hear once when it goes on for as many summons
    /// as make a crash loop.
    fn refused(&mut self, status: &str) {
        let timing = self.launch.timing;
        self.refused += 1;
        self.ask = Some(Instant::now() + timing.backoff_max);
        tracing::warn!(
            member = %self.launch.member,
            %status,
            times = self.refused,
            "co_staff::harness::launcher::Launcher::refused: the CLI asked for a sign-in"
        );
        if self.refused == timing.crash_ends {
            self.tell(&format!(
                "launcher for {}: its {} CLI asked for a sign-in at {} summons in a row, and {status}. It summons the \
                 member again every {:?}.",
                self.launch.member,
                self.launch.adapter.vendor(),
                self.refused,
                timing.backoff_max
            ));
        }
    }

    /// Counts a failed summon, and halts the member on a crash loop; else the next summon waits the backoff. The halt
    /// names a missing sign-in only when each summon of the loop said so.
    fn failed(&mut self, why: Why) {
        let (said, signed_out) = match why {
            Why::SignedOut(said) => (said, true),
            Why::Broke(said) => (said, false),
        };
        tracing::warn!(member = %self.launch.member, why = %said, "co_staff::harness::launcher::Launcher::failed");
        let timing = self.launch.timing;
        let now = Instant::now();
        self.failures.push_back(Failure {
            at: now,
            signed_out,
        });
        while self
            .failures
            .front()
            .is_some_and(|failure| now.duration_since(failure.at) > timing.crash_window)
        {
            self.failures.pop_front();
        }
        if self.failures.len() >= timing.crash_ends {
            let summons = self.failures.len();
            let why = match self.failures.iter().all(|failure| failure.signed_out) {
                true => format!(
                    "{said}; its own status said so at {summons} summons in a row"
                ),
                false => format!(
                    "its {} CLI failed {summons} summons in a row within {:?}; the last: {said}",
                    self.launch.adapter.vendor(),
                    timing.crash_window
                ),
            };
            return self.halt(&why);
        }
        self.ask = Some(now + self.backoff);
        self.backoff = (self.backoff * 2).min(timing.backoff_max);
    }

    /// Stops the running process and summons the member no more; the managers hear why once.
    fn halt(&mut self, why: &str) {
        if self.halted {
            return;
        }
        self.halted = true;
        self.ask = None;
        self.stop_turn();
        let member = self.launch.member.as_str();
        let text = format!(
            "launcher for {member}: {why}. It summons the member no more; once that is fixed, `launchctl kickstart -k \
             gui/$(id -u)/{LAUNCHD_PREFIX}.harness.{member}` starts a new launcher."
        );
        tracing::warn!(member = %member, %why, "co_staff::harness::launcher::Launcher::halt: halted the member");
        self.tell(&text);
    }

    fn tell(&self, text: &str) {
        if let Err(unanswered) = self.launch.mail.tell_managers(text) {
            tracing::warn!(
                member = %self.launch.member,
                %unanswered,
                "co_staff::harness::launcher::Launcher::tell: the managers' notice did not go"
            );
        }
    }

    /// Stops the running process. A fault that the check of its service found meanwhile halts the member once it ended.
    fn stop_turn(&mut self) {
        if let Some(why) = self.end_turn() {
            self.unsound(&why);
        }
    }

    /// Ends the running process's group: SIGTERM, then SIGKILL once `stop` passed with no exit. It gives the fault that the check
    /// of its service found meanwhile.
    fn end_turn(&mut self) -> Option<String> {
        let running = self.running.as_mut()?;
        running.stopped = true;
        running.stopping.store(true, Ordering::Release);
        let (run, pid) = (running.run, running.pid);
        let mut fault: Option<String> = None;
        for signal in [Signal::TERM, Signal::KILL] {
            Group(pid).signal(signal);
            let deadline = Instant::now() + self.launch.timing.stop;
            while let Ok(event) = self
                .events
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            {
                match event {
                    Event::Exited(exited, status) if exited == run => {
                        self.exited(status);
                        return fault;
                    }
                    Event::TurnGuard(checked, Guard::Open(why)) if checked == run => {
                        fault = Some(why);
                    }
                    Event::Stop(signal) => self.signal = self.signal.or(Some(signal)),
                    Event::Usage(read) => self.read(read),
                    // No check of a usage read ends here, since no turn runs beside a read.
                    Event::Line(..)
                    | Event::Exited(..)
                    | Event::Ring
                    | Event::TurnGuard(..)
                    | Event::UsageGuard(_)
                    | Event::Seat(_) => {}
                }
            }
        }
        tracing::warn!(
            member = %self.launch.member,
            pid,
            "co_staff::harness::launcher::Launcher::end_turn: the process group outlived its SIGKILL"
        );
        self.exited(Err(io::Error::from(io::ErrorKind::TimedOut)));
        fault
    }

    /// Whether the co build the launcher started on was replaced.
    fn moved(&self) -> bool {
        let Some(link) = &self.launch.build else {
            return false
        };
        fs::read_link(link).ok() != self.built
    }
}

/// Why the CLI's home was not set up for a summon.
#[derive(Debug, Error)]
enum SetupError {
    #[error(transparent)]
    Adapter(#[from] AdapterError),
    #[error(transparent)]
    Skill(#[from] Uncopied),
    #[error("{path}: {source}")]
    Io { path: PathBuf, source: io::Error },
}

impl SetupError {
    fn io(path: &Path) -> impl FnOnce(io::Error) -> SetupError {
        let path = path.to_owned();
        move |source| SetupError::Io { path, source }
    }
}
