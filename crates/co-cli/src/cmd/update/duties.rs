//! The rehearsal of the watcher's duties by a version, over a copy of the company's store and messages: a flood, one
//! thing told twice, a duty that never begins or a daemon that finds no rest show there.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    ffi::OsString,
    fmt,
    fs::{
        self,
        DirBuilder,
        File,
        OpenOptions,
    },
    io::{
        self,
        BufRead as _,
        BufReader,
        Seek as _,
        SeekFrom,
        Write as _,
    },
    iter,
    os::unix::fs::{
        DirBuilderExt as _,
        symlink,
    },
    path::{
        Path,
        PathBuf,
    },
    process::{
        self,
        Command as Process,
    },
    time::{
        Duration,
        Instant,
        SystemTime,
    },
};

use co_core::{
    At,
    Command,
    CommandRunner as _,
    DEVELOPER,
    Done,
    Env,
    HOST_SESSION,
    Home,
    IfThere as _,
    PullRequestRef,
    Refusal,
    RunError,
    SANDBOX,
    System,
    TEAM_LEAD,
    UNSTARTED,
    WATCHER,
    company::{
        MAIN,
        ORIGIN_MAIN,
        Settings,
    },
    daemon::StoreId,
};
use co_messages::messages::record::{
    Matter,
    MessageId,
    Record,
    Sent,
    Teller,
};
use co_store::{
    log::LogRow as _,
    roster::{
        self,
        Change,
        Roster,
    },
    store::ReadStore,
};
use co_sys::OwnFolder as _;
use co_watch::{
    diskspace,
    duty::{
        Duty,
        Records,
        Tell,
    },
    lastmerge,
    resolved,
    state::StateError,
    unseated::Unseated,
};
use jiff::{
    Timestamp,
    Zoned,
};

use super::{
    BUILT,
    trial::{
        CALL,
        Running,
        SERVES,
        TOOLS,
        Told as _,
    },
};
use crate::{
    cmd::{
        daemon::untaken::LeftFree,
        settings::Setting,
    },
    happened::Happened,
    unwound::Unwound,
};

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
/// The sandbox of a rehearsal.
pub const PROFILE: &str = include_str!("duties/sandbox.sb");
/// The log of its daemon, in its folder.
const DAEMON_LOG: &str = "daemon.log";
/// How long it takes from one look for a record to the next.
const LOOK: Duration = Duration::from_secs(1);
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
/// The duties that tell members of single rows. A first pass asks the builders of merged rows whether more is to come,
/// and each free row goes from one member to the next: both grow with the plans.
const OF_ROWS: [&str; 3] = [lastmerge::NAME, resolved::NAME, LeftFree::NAME];
/// The duties that tell of this machine, or of what no member can do in a copy.
const NOT_OF_THE_VERSION: [&str; 2] = [diskspace::NAME, LeftFree::NAME];
/// The most a daemon at rest may take of one core, in percent.
const AT_REST: u32 = 5;

/// What was wrong in a rehearsal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    /// The daemon ended before its time; its log says why.
    Stopped,
    /// The watcher sent this many messages, over [`MOST`].
    Flood(usize),
    /// Nobody was told of the ask that nobody began.
    Untold,
    /// That ask was told of this often.
    ToldAgain(usize),
    /// This often one duty told one address more than twice of one row, of the machine's disk, or of free rows that nobody
    /// took.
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
            Fault::Flood(sent) => write!(
                f,
                "the watcher sent {sent} messages, and {MOST} is the most"
            ),
            Fault::Untold => write!(
                f,
                "nobody was told of an ask that nobody began: its duty did not run, or missed it"
            ),
            Fault::ToldAgain(times) => {
                write!(f, "an ask that nobody began was told of {times} times")
            }
            Fault::Repeated(times) => write!(
                f,
                "{times} times somebody was told more than twice of one row, of the disk, or of free rows that nobody took"
            ),
            Fault::Restless(percent) => write!(
                f,
                "the daemon at rest took {percent} % of a core, and {AT_REST} % is the most"
            ),
            Fault::NoRuns => write!(
                f,
                "the watch over the runs left no record: its duty did not begin"
            ),
        }
    }
}

/// What a rehearsal found.
#[derive(Debug)]
pub struct Rehearsed {
    /// What was wrong.
    pub faults: Vec<Fault>,
    /// What it found of the reviews of the open requests; none where it never got to them.
    pub seats: Option<Seats>,
    /// Whether a day began meanwhile: what the watcher says by the day is then among its messages.
    midnight: bool,
    /// What the watcher said, or why its daemon ended.
    said: String,
    /// The rehearsal's folder, which stays where something was wrong.
    folder: PathBuf,
}

impl fmt::Display for Rehearsed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("the rehearsal of its duties found:")?;
        for fault in &self.faults {
            write!(f, "\n- {fault}")?;
        }
        if let Some(seats) = &self.seats {
            write!(f, "\nIt {seats}.")?;
        }
        if self.midnight {
            f.write_str("\nA day began meanwhile, so what comes by the day is among the messages.")?;
        }
        write!(
            f,
            "\n{}\nits folder stays for a week: {}",
            self.said,
            self.folder.display()
        )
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

/// What the daemon of a version found of the reviews of the company's open requests.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Seats {
    /// How many open requests it went through.
    pub looked: usize,
    /// Of how many of those nothing told how they stand, as GitHub is silent in a rehearsal.
    pub unread: usize,
    /// Those that lack a review, with neither a seat for it nor a reason why none is open.
    pub unseated: Vec<PullRequestRef>,
}

impl Seats {
    /// As the duty that looks for them left it in `records`; none where it never looked: that nothing was found says
    /// nothing then.
    fn read(records: &Records) -> Result<Option<Seats>, Refusal> {
        let told = records.told::<Unseated>().map_err(Refusal::of)?;
        Ok(told.looked().map(|looked| Seats {
            looked,
            unread: told.unread(),
            unseated: told.requests().cloned().collect(),
        }))
    }
}

impl fmt::Display for Seats {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Seats {
            looked,
            unread,
            unseated,
        } = self;
        write!(f, "went through {looked} open requests")?;
        if *unread > 0 {
            write!(
                f,
                "; GitHub or their task told nothing of {unread}, so whether a review of those lacks its seat is not known"
            )?;
        }
        let known = looked.saturating_sub(*unread);
        if unseated.is_empty() {
            return match known {
                0 => Ok(()),
                known => write!(
                    f,
                    "; for each review that {known} of them lack there is a seat, or why there is none"
                ),
            };
        }
        let unseated: Vec<String> = unseated.iter().map(ToString::to_string).collect();
        write!(
            f,
            "; nobody was called for a review of {}, and nothing says why",
            unseated.join(", ")
        )
    }
}

impl Company<'_> {
    /// What the daemon of `program` finds of the reviews of the open requests, in a copy in `folder`, which goes but where
    /// that fails; none where it does not get to them within `most`. GitHub answers nothing there: what the store alone
    /// tells is looked at.
    pub fn seats(
        &self,
        program: &Path,
        folder: &Path,
        most: Duration,
    ) -> Result<Option<Seats>, Refusal> {
        let copy = Copy::lay(self, program, &tables(program), folder)?;
        let seats = copy.seats(most)?;
        copy.folder.goes();
        Ok(seats)
    }

    /// Has `program` run the duties over a copy. The folder of one that found something, or that did not run through, stays.
    pub fn rehearse(&self, program: &Path) -> Result<Rehearsed, Refusal> {
        let folder = self
            .home
            .path()
            .join(FOLDER)
            .join(process::id().to_string());
        let today = || Zoned::now().date();
        let began = today();
        let (faults, said, seats) = match Copy::lay(
            self,
            program,
            &tables(program),
            &folder,
        )?
        .faults(self.pace)
        {
            Ok((faults, said, seats)) => {
                (faults, format!("What the watcher said:\n{said}"), seats)
            }
            Err(Broken::Daemon(why)) => (vec![Fault::Stopped], why.to_string(), None),
            Err(Broken::Rehearsal(why)) => return Err(why),
        };
        if faults.is_empty() {
            folder.goes();
        }
        Ok(Rehearsed {
            faults,
            seats,
            midnight: today() != began,
            said,
            folder,
        })
    }
}

/// The tables of the checkout that holds `program` in its `bin`.
fn tables(program: &Path) -> PathBuf {
    program
        .parent()
        .and_then(Path::parent)
        .unwrap_or(program)
        .join(BUILT)
}

/// A store of made-up content, over which a version reads what the one before it keeps.
pub struct Handover<'a> {
    /// The home of whoever tries the version.
    pub home: &'a Home,
    /// The store.
    pub store: &'a Path,
    /// How long each of the two daemons runs: a duty takes its first turn at once.
    pub turns: Duration,
}

/// Whether a sandbox starts here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sandbox {
    /// It does.
    Starts,
    /// Not here, inside another one, such as the lock on a member's commands.
    Within,
    /// This system has none: only macOS does.
    Unknown,
}

impl Handover<'_> {
    /// Whether the sandbox that the daemons run in starts here. Refused where it fails otherwise, which says nothing of
    /// either.
    pub fn sandbox() -> Result<Sandbox, RunError> {
        if !Path::new(SANDBOX).exists() {
            return Ok(Sandbox::Unknown);
        }
        let argv = [SANDBOX, "-p", "(version 1)(allow default)", "/usr/bin/true"]
            .map(str::to_owned);
        let done = System::default().run(&Command::new(argv, CALL))?;
        if done.code == Some(UNSTARTED) {
            return Ok(Sandbox::Within);
        }
        done.checked().map(|_| Sandbox::Starts)
    }

    /// Has the daemon of `before` write its duties' records over a copy in `folder`, by the tables that it serves with: it
    /// may refuse a key that those of `program`, for which the records are, already hold.
    pub fn left_by(
        &self,
        before: &Path,
        program: &Path,
        folder: &Path,
    ) -> Result<Left, Refusal> {
        let company = Company {
            home: self.home,
            store: self.store,
            pace: PACE,
        };
        let in_before = |why: String| {
            Refusal::new(format!("the version before, {}: {why}", before.display()))
        };
        // The name that serves is a link, and the settings lie beside what it leads to.
        let serves = before
            .canonicalize()
            .map_err(|e| in_before(e.to_string()))?;
        let copy = Copy::lay(&company, &serves, &tables(before), folder)?;
        copy.turns(self.turns)
            .map_err(|why| in_before(why.to_string()))?;
        let left = Left {
            copy,
            program: program.to_owned(),
            turns: self.turns,
        };
        match left.count()? {
            0 => Err(in_before("its duties left no record".to_owned())),
            _ => Ok(left),
        }
    }
}

/// What the daemon of a version left for the next.
pub struct Left {
    copy: Copy,
    program: PathBuf,
    turns: Duration,
}

impl Left {
    /// The folder of its duties' records.
    pub fn records(&self) -> PathBuf {
        Records::of(&self.copy.home(), &self.copy.id).folder
    }

    fn count(&self) -> Result<usize, Refusal> {
        let records = self.records();
        let count = || {
            Ok(fs::read_dir(&records)?
                .collect::<io::Result<Vec<_>>>()?
                .len())
        };
        count()
            .map_err(|e: io::Error| Refusal::new(format!("{}: {e}", records.display())))
    }

    /// Has the daemon of the program under trial read them: how many there were. Refused where one doesn't read, with the
    /// duty and the reason as the daemon's log names them; the folder then stays.
    pub fn read(self) -> Result<usize, Refusal> {
        let left = self.count()?;
        self.copy
            .lay_program(&self.program, &tables(&self.program))?;
        let unread = self.copy.turns(self.turns)?;
        if !unread.is_empty() {
            let unread: Vec<String> = unread.into_iter().collect();
            return Err(Refusal::new(format!(
                "what the version before wrote does not read:\n{}",
                unread.join("\n")
            )));
        }
        self.copy.folder.goes();
        Ok(left)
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
    /// Lays the copy for `company` in `folder`: `program`, its settings and `tables`, then the parts of the store that
    /// [`COPIED`] names, and the messages.
    fn lay(
        company: &Company<'_>,
        program: &Path,
        tables: &Path,
        folder: &Path,
    ) -> Result<Copy, Refusal> {
        let at = |e: io::Error| Refusal::new(format!("{}: {e}", folder.display()));
        let unwound = Unwound::hold().map_err(at)?;
        folder.remove_own().map_err(at)?;
        DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(folder)
            .map_err(at)?;
        let folder = folder.canonicalize().map_err(at)?;
        let git = Env::current()
            .real_tool("git", &folder)
            .display()
            .to_string();
        let git = Command::new([git, "--exec-path".to_owned()], CALL)
            .env(Env::current().real());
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
        copy.lay_program(program, tables)?;
        copy.lay_store(company.store).map_err(at)?;
        if Roster::of(&ReadStore::folder(&store))?
            .full_hold()
            .is_some()
        {
            copy.lift().map_err(at)?;
        }
        copy.commits(&store, "tasks", ".")?;
        let messages = company
            .home
            .state_dir(&StoreId::of(company.store)?)
            .join(MESSAGES);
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

    /// Lays the checkout that holds `program`, its settings and `tables`, in place of one that stands.
    fn lay_program(&self, program: &Path, tables: &Path) -> Result<(), Refusal> {
        let checkout = self.checkout();
        self.lay_files(program, tables)
            .map_err(|e| Refusal::new(format!("{}: {e}", checkout.display())))?;
        self.commits(&checkout, &MAIN, BUILT)?;
        self.git(&checkout, &["update-ref", &ORIGIN_MAIN, "HEAD"])
    }

    fn lay_files(&self, program: &Path, tables: &Path) -> io::Result<()> {
        fs::remove_dir_all(self.checkout()).if_there()?;
        let bin = self.checkout().join("bin");
        fs::create_dir_all(&bin)?;
        for file in [self.program(), self.member()] {
            fs::copy(program, &file)?;
            fs::copy(Settings::beside(program), Settings::beside(&file))?;
        }
        symlink(&self.git, bin.join("git"))?;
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
        writeln!(
            OpenOptions::new().append(true).open(log)?,
            "{}",
            lifted.line()?
        )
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
        // git's upkeep of a large copy runs in the background, and would still write there as the copy goes.
        self.git(folder, &["config", "maintenance.auto", "false"])?;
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
        let set = set
            .map(|(name, path)| ["-D".to_owned(), format!("{name}={}", path.display())]);
        let begins = [SANDBOX, "-p", PROFILE].map(str::to_owned);
        let ends = [program.display().to_string()];
        begins
            .into_iter()
            .chain(set.into_iter().flatten())
            .chain(ends)
            .collect()
    }

    /// Starts the daemon of the laid program over the copy.
    fn daemon(&self) -> Result<Running<'_>, Refusal> {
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
        Running::start(name, daemon, &self.folder.join(DAEMON_LOG), &self.unwound)
    }

    /// Lets the daemon of the laid program take the first turn of each duty, for `time` from when it serves: the records that
    /// did not read, each by a line for people. What the daemon wrote down decides, and its log where it is of a version that
    /// writes nothing down. Some come before it serves.
    fn turns(&self, time: Duration) -> Result<BTreeSet<String>, Refusal> {
        let from = Timestamp::now();
        let mut daemon = self.daemon()?;
        let before = daemon.until(&[SERVES])?;
        let is_unread = |line: &str| StateError::unread(line).is_some();
        let mut unread = daemon.says(time, is_unread)?;
        unread.extend(before.into_iter().filter(|line| is_unread(line)));
        drop(daemon);
        let state = self.state();
        let told = Happened::of_last(&state, from)
            .map_err(|e| Refusal::new(format!("{}: {e}", state.display())))?;
        let Some(told) = told else {
            return Ok(unread);
        };
        let told: BTreeSet<_> = told.iter().filter_map(|one| one.what.unread()).collect();
        // The lines of the log say why.
        Ok(match told.is_empty() {
            true => told,
            false => &told | &unread,
        })
    }

    /// Lets the daemon of the laid program run until its duty went through the open requests, for `most` at the longest.
    /// Nothing announces a duty's record, so it is looked for each second.
    fn seats(&self, most: Duration) -> Result<Option<Seats>, Refusal> {
        let records = Records::of(&self.home(), &self.id);
        let mut daemon = self.daemon()?;
        daemon.until(&[SERVES])?;
        let ends = Instant::now() + most;
        loop {
            let seats = Seats::read(&records)?;
            if seats.is_some() || Instant::now() >= ends {
                return Ok(seats);
            }
            daemon.runs(LOOK)?;
        }
    }

    /// Serves the copy, has a team lead ask a developer, and reads what the watcher said by the end: what was wrong,
    /// what it said, and what its daemon found of the reviews.
    fn faults(&self, pace: Pace) -> Result<(Vec<Fault>, Said, Option<Seats>), Broken> {
        let log = Messages::of(&self.state())?;
        let mut daemon = self.daemon()?;
        let served = self.serves(&mut daemon, &log, pace);
        let (asked, restless) = served.map_err(|why| match daemon.has_ended() {
            true => Broken::Daemon(why),
            false => Broken::Rehearsal(why),
        })?;
        drop(daemon);
        let said = Said::of(log.records()?);
        let mut faults = said.faults(asked);
        faults.extend(restless);
        // A company that watches no runs has no such record.
        let watched = self
            .checkout()
            .join(BUILT)
            .join(Setting::Runs.file())
            .exists();
        let records = Records::of(&self.home(), &self.id);
        if watched && !records.folder.join("runs.json").exists() {
            faults.push(Fault::NoRuns);
        }
        let seats = Seats::read(&records)?;
        Ok((faults, said, seats))
    }

    /// The ask of the first team lead to the first developer, once the daemon has read the messages.
    fn asked(
        &self,
        daemon: &mut Running<'_>,
        log: &Messages,
        again: Duration,
    ) -> Result<MessageId, Refusal> {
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
        let send = [
            "msg",
            "send",
            &developer.session,
            "--ask",
            "--body-file",
            "-",
        ];
        let done = self.call(
            &lead.session,
            &send,
            "The rehearsal asks: is anybody there?\n",
        )?;
        if !done.succeeded() {
            let told = done.told();
            return Err(Refusal::new(format!(
                "the rehearsal's ask was not taken: {told}"
            )));
        }
        log.last_of(&lead.session)
    }

    /// Lets `daemon` serve for its time: the ask that nobody began, and what it took too much of at rest.
    fn serves(
        &self,
        daemon: &mut Running<'_>,
        log: &Messages,
        pace: Pace,
    ) -> Result<(MessageId, Option<Fault>), Refusal> {
        daemon.until(&[SERVES])?;
        let asked = self.asked(daemon, log, pace.again)?;
        daemon.runs(pace.begins)?;
        let began = Worked::of(daemon)?;
        daemon.runs(pace.rests)?;
        let rested = Worked::of(daemon)?;
        daemon.runs(pace.tells)?;
        Ok((asked, rested.since(began).restless(pace.rests)))
    }

    /// Runs `co <args>` in the sandbox as the session `session` does, `input` on its standard input.
    fn call(&self, session: &str, args: &[&str], input: &str) -> Result<Done, Refusal> {
        let shell =
            ["/bin/sh", "-c", include_str!("trial/member.sh"), "sh"].map(str::to_owned);
        let args = args.iter().map(|arg| (*arg).to_owned());
        let argv = shell
            .into_iter()
            .chain(self.sandboxed(&self.member()))
            .chain(args);
        let mut env = self.env();
        env.0.insert("CO_STORE".into(), self.store().into());
        env.0.insert(HOST_SESSION.into(), session.into());
        let call = Command::new(argv, CALL)
            .cwd(self.home().path())
            .env(env)
            .input(input);
        Ok(System::default().run(&call)?)
    }
}

/// The folder of a step that passed.
pub(crate) trait Passes {
    /// Removes it. One that does not go says nothing of the version: it is told, and stays for the next trial, or for [`OldRehearsals`].
    fn goes(&self);
}

impl Passes for Path {
    fn goes(&self) {
        if let Err(error) = self.remove_own() {
            tracing::warn!(folder = %self.display(), %error, "the folder of a trial that passed stays");
        }
    }
}

/// A folder or a file that a copy takes: what is a link, or a lock, stays behind.
pub trait CopyInto {
    /// Copies this file or folder to `to`.
    fn copy_into(&self, to: &Path) -> io::Result<()>;
    /// Copies those of `names` in this folder into the folder `to`. One that is gone by now is passed over: whoever
    /// writes a file anew lays it beside the old one for a moment.
    fn copy_each(
        &self,
        names: impl IntoIterator<Item = io::Result<OsString>>,
        to: &Path,
    ) -> io::Result<()>;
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

    fn copy_each(
        &self,
        names: impl IntoIterator<Item = io::Result<OsString>>,
        to: &Path,
    ) -> io::Result<()> {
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
        let ps = ["/bin/ps", "-o", "time=", "-p", &running.pid().to_string()]
            .map(str::to_owned);
        let said = System::default()
            .run(&Command::new(ps, CALL))
            .and_then(Done::checked)?
            .stdout;
        let said = String::from_utf8_lossy(&said);
        let seconds = said.trim().split(':').try_fold(0.0, |sum, part| {
            part.parse::<f64>().ok().map(|part| sum * 60.0 + part)
        });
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

/// The messages log of a daemon, from where it stood.
pub(crate) struct Messages {
    file: PathBuf,
    from: u64,
}

impl Messages {
    /// That of the daemon whose state is `state`, from its end now. A company that sent no message yet has none; the daemon
    /// starts one.
    pub(crate) fn of(state: &Path) -> Result<Messages, Refusal> {
        let file = state.join(MESSAGES).join(LOG);
        let log = Messages { file, from: 0 };
        let stands = fs::metadata(&log.file).if_there();
        let from = stands
            .map_err(|e| log.unread(e))?
            .map_or(0, |file| file.len());
        Ok(Messages { from, ..log })
    }

    fn unread(&self, error: io::Error) -> Refusal {
        Refusal::new(format!("{}: {error}", self.file.display()))
    }

    /// Its lines since.
    fn lines(&self) -> io::Result<Vec<String>> {
        let mut file = File::open(&self.file)?;
        file.seek(SeekFrom::Start(self.from))?;
        BufReader::new(file).lines().collect()
    }

    /// Its records since.
    fn records(&self) -> Result<Vec<Record>, Refusal> {
        let lines = self.lines().map_err(|e| self.unread(e))?;
        let records = lines.iter().map(|line| serde_json::from_str(line));
        let records: Result<_, _> = records.collect();
        records.map_err(|e| self.unread(e.into()))
    }

    /// The last message that `sender` sent since. The daemon may be writing its last line.
    pub(crate) fn last_of(&self, sender: &str) -> Result<MessageId, Refusal> {
        let lines = self.lines().map_err(|e| self.unread(e))?;
        let mut records = lines
            .iter()
            .rev()
            .filter_map(|line| serde_json::from_str(line).ok());
        let sent = records.find_map(|record| match record {
            Record::Sent(sent) if sent.sender == sender => Some(sent.id),
            _ => None,
        });
        sent.ok_or_else(|| {
            Refusal::new(format!(
                "no message of {sender} is in {}",
                self.file.display()
            ))
        })
    }
}

/// The messages that the watcher sent.
#[derive(Debug)]
pub struct Said(Vec<Sent>);

impl Said {
    /// Those among `records`.
    pub fn of(records: impl IntoIterator<Item = Record>) -> Said {
        let sent = records.into_iter().filter_map(|record| match record {
            Record::Sent(sent) if sent.sender == WATCHER => Some(sent),
            _ => None,
        });
        Said(sent.collect())
    }

    /// What is wrong with them, where `asked` is the ask that nobody began. What a duty of [`OF_ROWS`] tells of a row counts
    /// apart, by the duty, the row and whom it tells, and so does what one of [`NOT_OF_THE_VERSION`] tells of none.
    pub fn faults(&self, asked: MessageId) -> Vec<Fault> {
        let mut repeats: BTreeMap<(&str, Option<&Matter>, &str), usize> = BTreeMap::new();
        let (mut told, mut others) = (0, 0);
        for sent in &self.0 {
            let Some(Teller { duty, of }) = &sent.teller else {
                others += 1;
                continue;
            };
            let duty = duty.as_str();
            let apart = match of {
                Some(Matter::Message(id)) if *id == asked => {
                    told += 1;
                    continue;
                }
                Some(Matter::Message(_)) => false,
                Some(Matter::Row(_)) => OF_ROWS.contains(&duty),
                None => NOT_OF_THE_VERSION.contains(&duty),
            };
            if apart {
                *repeats
                    .entry((duty, of.as_ref(), &sent.address))
                    .or_default() += 1;
            } else {
                others += 1;
            }
        }
        let repeated = repeats.values().filter(|times| **times > TWICE).count();
        [
            (others > MOST).then_some(Fault::Flood(others)),
            (told == 0).then_some(Fault::Untold),
            (told > TWICE).then_some(Fault::ToldAgain(told)),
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
    const EVERY: Duration = Duration::from_secs(60 * 60);
    /// It tells nobody.
    const WAITS: bool = false;
    type Told = ();
    type Error = io::Error;

    fn pass(&mut self, _told: &mut (), now: Timestamp) -> io::Result<Vec<Tell>> {
        let now = SystemTime::from(now);
        for entry in fs::read_dir(&self.folder).if_there()?.into_iter().flatten() {
            let entry = entry?;
            let laid = entry.metadata()?.modified()?;
            if now.duration_since(laid).is_ok_and(|age| age > KEPT) {
                entry.path().remove_own()?;
            }
        }
        Ok(Vec::new())
    }
}
