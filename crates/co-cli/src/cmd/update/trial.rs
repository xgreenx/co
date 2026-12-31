//! The trial of a program on a store of its own, before anybody is served by it: the gate holds a take and the end of a
//! turn, a request is linked and gets its verdict, the ringer ticks, and a manager and two members send, wait, read and
//! answer. It starts no claude and reaches neither GitHub nor the company's store.

use std::{
    collections::BTreeSet,
    fmt,
    fs::{
        self,
        File,
    },
    io::{
        self,
        BufRead as _,
        BufReader,
        Write as _,
    },
    os::unix::fs::symlink,
    panic,
    path::{
        Path,
        PathBuf,
    },
    process::{
        Child,
        Command as Process,
        Stdio,
    },
    sync::mpsc::{
        self,
        Receiver,
    },
    thread,
    time::{
        Duration,
        Instant,
    },
};

use co_callers::Compiler;
use co_core::{
    At,
    Command,
    CommandRunner as _,
    Decision,
    Done,
    Env,
    HOST_SESSION,
    Home,
    Refusal,
    StartsAlone as _,
    System,
    company::{
        Settings,
        main_ref,
    },
    daemon::StoreId,
};
use co_store::{
    log::LogRow as _,
    roster::{
        self,
        Change,
    },
    store::{
        ReadStore,
        Store,
    },
    task::Tasks as _,
};
use co_sys::{
    FileLock,
    OwnFolder as _,
};
use jiff::Timestamp;
use rustix::process::{
    Pid,
    Signal,
    kill_process,
};

use super::{
    BUILDS,
    CURRENT,
    CommandPath,
    FIRST,
    duties::{
        self,
        Handover,
        Left,
        Messages,
        PACE,
        Passes as _,
        Sandbox,
        Seats,
    },
    version::Tail,
};
use crate::{
    cmd::{
        daemon::compiler::Carried,
        hook::Block,
        toolchain::TOOLCHAINS,
    },
    unwound::Unwound,
};

pub mod station;

use station::{
    Indexed,
    Station,
};

/// Its folder under the home folder: short, for the address of the daemon's socket lies below it.
const FOLDER: &str = ".cache/co-trial";
/// Where its processes find the system's tools.
pub(crate) const TOOLS: &str = "/usr/bin:/bin:/usr/sbin:/sbin";
/// The log of its daemon, below it.
const LOG: &str = "daemon.log";
/// The folder of its [`Samples`], below it.
const SAMPLES: &str = "samples";
/// How long one call may take.
pub(crate) const CALL: Duration = Duration::from_secs(120);
/// How the line of a daemon's log begins that says it serves. Its words stay: a trial listens to the log alone, which also
/// tells why a daemon ended before it served.
pub(crate) const SERVES: &str = "co daemon: serving on ";
/// How long the daemon of each version runs for the records of its duties, which each opens at its first turn, at once.
const TURNS: Duration = Duration::from_secs(20);
/// How long the daemon of a version may take to go through the reviews of the open requests: it learns of the seats first, and
/// rests between two turns.
const REVIEWS: Duration = Duration::from_secs(45);
/// How long either may take to end once told.
const END: Duration = Duration::from_secs(10);

/// What has the daemon ring, which it does in a trial with this word alone.
const RINGS: &str = "--rings";

/// The task that the manager opens first.
const TASK: &str = "T-0001";
/// The one request, and its head.
const LINK: &str = "https://github.com/trial/trial/pull/1";
const HEAD: &str = "7e57ed0000000000000000000000000000000001";

/// Who tries the program of a version.
pub trait Tries {
    /// Tries `program`, which reads its settings beside it. Refused at the first step that fails, by its name, and where
    /// a step could not be tried.
    fn run(&self, program: &Path) -> Result<Passed, Refusal>;
}

/// What a program that passed its trial read of the records that the duties of the version before left.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Passed {
    /// All of them.
    Read {
        /// How many.
        records: usize,
        /// What it found of the reviews of the company's open requests.
        reviews: Reviews,
        /// What came of the index of callers that it was to make.
        index: Indexed,
    },
    /// None: no version serves here.
    NoneServes,
    /// None: this system has no sandbox to run the duties in.
    NoSandbox,
}

/// What a program under trial found of the reviews of the company's open requests.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reviews {
    /// Nothing: there is no store of a company here.
    NoStore,
    /// Nothing: neither it nor the version before got to them.
    Unreached,
    /// It went through them.
    Found(Seats),
}

impl fmt::Display for Reviews {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Reviews::NoStore => f.write_str(
                "looked at no review of an open request, for no company has its store here",
            ),
            Reviews::Unreached => f.write_str(
                "did not get to the reviews of the open requests, nor does the version before: whether one waits for \
                 nobody is not known",
            ),
            Reviews::Found(seats) => seats.fmt(f),
        }
    }
}

impl fmt::Display for Passed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Passed::Read {
                records,
                reviews,
                index,
            } => {
                write!(
                    f,
                    "read the {records} records that the version before left, and it {reviews}; {index}"
                )
            }
            Passed::NoneServes => {
                f.write_str("read no record, for no version serves here")
            }
            Passed::NoSandbox => f.write_str(
                "read no record, for this system has no sandbox for the duties",
            ),
        }
    }
}

/// What answers a trial's program for GitHub: a shell script after the lines that set `base`, `head` and `link`.
pub const GITHUB: &str = include_str!("trial/gh.sh");

/// What a trial gives the program it tries: the files that the tried program brings itself, for a version may ask more of
/// them than the one before.
pub(crate) struct Samples;

impl Samples {
    /// The words of the call by which a program lays its own, before the folder.
    const CALL: [&str; 2] = ["update", "samples"];
    /// The number of the compiler that the program reads code with; empty where it carries no clippy of its own for that.
    const COMPILER: &str = "compiler.txt";
    const GITHUB: &str = "gh.sh";
    /// How the program is asked for an index.
    const INDEX: &str = "index.sh";
    const PLAN: &str = "plan.md";
    const REVIEW: &str = "review.json";
    const SPLIT: &str = "split.toml";
    const TURN: &str = "turn.json";

    /// Each file of this version.
    const FILES: [(&str, &str); 7] = [
        (
            Samples::COMPILER,
            match Carried::OURS.packed {
                [] => "",
                _ => Compiler::SERVES.version(),
            },
        ),
        (Samples::GITHUB, GITHUB),
        (Samples::INDEX, include_str!("trial/index.sh")),
        (Samples::PLAN, include_str!("trial/plan.md")),
        (Samples::REVIEW, include_str!("trial/review.json")),
        (Samples::SPLIT, include_str!("trial/split.toml")),
        (Samples::TURN, include_str!("trial/turn.json")),
    ];

    /// Writes those of this version into `folder`.
    pub(crate) fn lay(folder: &Path) -> io::Result<()> {
        fs::create_dir_all(folder)?;
        Samples::FILES
            .iter()
            .try_for_each(|(name, text)| fs::write(folder.join(name), text))
    }
}

/// The trial in a folder of its own under a home, which holds the last one that failed until the next.
pub struct Trial {
    /// That home.
    pub home: Home,
    /// What answers for GitHub in place of the tried program's own, such as that of another version.
    pub github: Option<String>,
    /// The program that serves, whose records the next one has to read; none there on a machine that no version serves.
    pub before: PathBuf,
    /// The company's store, over a copy of which the program looks for requests that nobody was called for; none for a
    /// trial that has no company.
    pub store: Option<PathBuf>,
}

impl Trial {
    /// The trial under `home` of a program for the checkout `main`, as a version gives it to the next one.
    pub fn at(home: Home, main: &Path) -> Trial {
        Trial {
            home,
            github: None,
            before: main.join("bin").join(CURRENT),
            store: Some(Store::company_folder(main)),
        }
    }

    /// Whether the duties of a version run here.
    fn duties(&self) -> Result<Duties, Refusal> {
        if !self.before.exists() {
            return Ok(Duties::Without(Passed::NoneServes));
        }
        let sandbox = Handover::sandbox()
            .map_err(|why| Refusal::new(format!("records: the sandbox: {why}")))?;
        Ok(match sandbox {
            Sandbox::Starts => Duties::Run,
            Sandbox::Within => Duties::Untried,
            Sandbox::Unknown => Duties::Without(Passed::NoSandbox),
        })
    }

    /// How many records of the version that serves the program of `place` reads.
    fn records(&self, place: &Place) -> Result<usize, Refusal> {
        let handover = Handover {
            home: &self.home,
            store: &place.store(),
            turns: TURNS,
        };
        let left =
            handover.left_by(&self.before, &place.program, &place.folder.join("r"));
        left.and_then(Left::read)
            .map_err(|why| Refusal::new(format!("records: {why}")))
    }

    /// What came of the index that the program of `place` was to make.
    fn index(&self, place: &Place) -> Result<Indexed, Refusal> {
        let folder = place.folder.join("i");
        let at = |e: io::Error| Refusal::new(format!("{}: {e}", folder.display()));
        fs::create_dir(&folder).map_err(at)?;
        let station = Station {
            program: place.program.clone(),
            folder: folder.clone(),
            samples: place.folder.join(SAMPLES),
            toolchains: self.home.work().join(BUILDS).join(TOOLCHAINS),
            env: place.env(),
            hosts: Station::HOSTS.map(str::to_owned).to_vec(),
            longest: Station::LONGEST,
        };
        station.run(&place.unwound)
    }

    /// What the duties of the program of `place` read and found, and then its other steps. The open requests are gone through
    /// beside all that, for a daemon takes its time over them, and so is the index made.
    fn beside(&self, place: &Place) -> Result<Passed, Refusal> {
        let (reviews, index, records) = thread::scope(|scope| {
            let reviews = scope.spawn(|| self.reviews(place));
            let index = scope.spawn(|| self.index(place));
            let records = self
                .records(place)
                .and_then(|records| place.steps().map(|()| records));
            let reviews = reviews
                .join()
                .unwrap_or_else(|panic| panic::resume_unwind(panic));
            let index = index
                .join()
                .unwrap_or_else(|panic| panic::resume_unwind(panic));
            (reviews, index, records)
        });
        Ok(Passed::Read {
            records: records?,
            reviews: reviews.map_err(|why| Refusal::new(format!("reviews: {why}")))?,
            index: index.map_err(|why| Refusal::new(format!("index: {why}")))?,
        })
    }
}

/// Whether the duties of a version run in a trial.
enum Duties {
    /// They do.
    Run,
    /// They need not, and the trial passes so.
    Without(Passed),
    /// They could not be tried: a sandbox starts nowhere inside another one.
    Untried,
}

impl Trial {
    /// What the program of `place` finds of the reviews of the company's open requests, which stops no version: one may
    /// lack a seat for a reason outside of it. Refused where it gets to them in neither of two looks and the version before does.
    fn reviews(&self, place: &Place) -> Result<Reviews, Refusal> {
        let there = self.store.as_ref().filter(|store| store.exists());
        let Some(store) = there else {
            return Ok(Reviews::NoStore);
        };
        let company = duties::Company {
            home: &self.home,
            store,
            pace: PACE,
        };
        let of =
            |program: &Path| company.seats(program, &place.folder.join("s"), REVIEWS);
        if let Some(seats) = of(&place.program)? {
            return Ok(Reviews::Found(seats));
        }
        // The name that serves is a link, and the settings lie beside what it leads to.
        let before = self.before.canonicalize().map_err(Refusal::of)?;
        match of(&before)? {
            None => Ok(Reviews::Unreached),
            // The other steps ran beside the first look, and maybe not beside that of the version before.
            Some(_) => of(&place.program)?.map(Reviews::Found).ok_or_else(|| {
                Refusal::new(
                    "it did not get to the reviews of the open requests in two looks, and the version before does",
                )
            }),
        }
    }
}

impl Tries for Trial {
    fn run(&self, program: &Path) -> Result<Passed, Refusal> {
        let folder = self.home.path().join(FOLDER);
        let at = |e: io::Error| Refusal::new(format!("{}: {e}", folder.display()));
        fs::create_dir_all(folder.parent().unwrap_or(&folder)).map_err(at)?;
        let Some(_held) =
            FileLock::try_open(&folder.with_extension("lock")).map_err(at)?
        else {
            return Err(Refusal::new(format!(
                "another trial is under way in {}: try again once it has ended",
                folder.display()
            )));
        };
        folder.remove_own().map_err(at)?;
        let place = Place {
            unwound: Unwound::hold().map_err(at)?,
            claude: program.with_file_name("claude"),
            program: program.to_owned(),
            folder: folder.clone(),
            github: self.github.as_deref(),
        };
        let _member = Beside::lay(program, &place.claude)?;
        place.lay().map_err(at)?;
        let stays = |why| {
            Refusal::new(format!(
                "{why}\n{}its folder stays: {}",
                place.logs(),
                folder.display()
            ))
        };
        // Before all other steps: some run beside each other, and read them.
        place
            .samples()
            .map_err(|why| stays(Refusal::new(format!("samples: {why}"))))?;
        let passed = match self.duties().map_err(stays)? {
            Duties::Run => Some(self.beside(&place).map_err(stays)?),
            Duties::Without(passed) => {
                place.steps().map_err(stays)?;
                Some(passed)
            }
            Duties::Untried => {
                place.steps().map_err(stays)?;
                None
            }
        };
        folder.goes();
        passed.ok_or_else(|| {
            Refusal::new(
                "not tried: the records that the version before left. Their duties run in a sandbox, and none starts \
                 inside another one, such as the lock on this session's commands. Each other step passed. Run it from a \
                 session or a terminal outside the lock, or leave it to the daemon, which tries each version it brings",
            )
        })
    }
}

/// The files a trial lays beside its program; dropped, it takes them away.
struct Beside(Vec<PathBuf>);

impl Beside {
    /// Copies `program` and its settings to `claude`, the name by which the daemon knows a member's session. Refused where
    /// a file stands there that is no such copy: it is somebody's own. One that a killed trial left is used, and stays.
    fn lay(program: &Path, claude: &Path) -> Result<Beside, Refusal> {
        let mut laid = Beside(Vec::new());
        for (from, to) in [
            (program.to_owned(), claude.to_owned()),
            (Settings::beside(program), Settings::beside(claude)),
        ] {
            let at = |path: &Path, e: &io::Error| {
                Refusal::new(format!("{}: {e}", path.display()))
            };
            let bytes = fs::read(&from).map_err(|e| at(&from, &e))?;
            match File::create_new(&to) {
                Ok(_) => {
                    laid.0.push(to.clone());
                    fs::copy(&from, &to).map_err(|e| at(&to, &e))?;
                }
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                    if fs::read(&to).map_err(|e| at(&to, &e))? != bytes {
                        return Err(Refusal::new(format!(
                            "{} stands there already, and the trial needs that name for a copy of the program: try the \
                             program in a folder of its own",
                            to.display()
                        )));
                    }
                }
                Err(e) => return Err(at(&to, &e)),
            }
        }
        Ok(laid)
    }
}

impl Drop for Beside {
    fn drop(&mut self) {
        for path in &self.0 {
            // One that stays is used by the next trial, or refuses it by its name.
            drop(fs::remove_file(path));
        }
    }
}

/// Who takes part.
#[derive(Clone, Copy)]
enum Who {
    Manager,
    First,
    Second,
}

impl Who {
    const ALL: [Who; 3] = [Who::Manager, Who::First, Who::Second];

    fn name(self) -> &'static str {
        match self {
            Who::Manager => "boss",
            Who::First => "trial-a",
            Who::Second => "trial-b",
        }
    }

    fn role(self) -> &'static str {
        match self {
            Who::Manager => "manager",
            Who::First | Who::Second => "developer",
        }
    }

    fn session(self) -> String {
        format!("local_{}", self.name())
    }
}

/// A trial's folder, which is the home of each of its processes, and the program it tries.
struct Place<'a> {
    folder: PathBuf,
    /// What answers its programs for GitHub in place of the program's own sample.
    github: Option<&'a str>,
    program: PathBuf,
    /// Its copy that a member's session runs as: the daemon knows a claude by the name of its file.
    claude: PathBuf,
    /// The signals that end the trial, so that none of its processes outlives it.
    unwound: Unwound,
}

impl Place<'_> {
    fn store(&self) -> PathBuf {
        self.folder.join("store")
    }

    fn file(&self, name: &str) -> String {
        self.folder.join(name).display().to_string()
    }

    /// Its files, but for those that the store's first commit makes.
    fn lay(&self) -> io::Result<()> {
        let home = Home::at(&self.folder);
        for folder in [
            home.claude_sessions(),
            home.watcher(),
            self.folder.join("bin"),
            self.store().join(roster::FOLDER),
        ] {
            fs::create_dir_all(folder)?;
        }
        // The git that the company runs with: the system's own may be older than co needs.
        let git = Env::current().real_tool("git", &self.folder);
        symlink(git, self.folder.join("bin/git"))?;
        Samples::lay(&self.folder.join(SAMPLES))?;
        let mut staff =
            File::create(self.store().join(roster::FOLDER).join("events.jsonl"))?;
        for who in Who::ALL {
            let hired = Change::Hired {
                at: At::from(Timestamp::now()),
                session: who.session(),
                name: who.name().to_owned(),
                role: who.role().to_owned(),
                harness: roster::CLAUDE.to_owned(),
            };
            writeln!(staff, "{}", hired.line()?)?;
        }
        Ok(())
    }

    /// The last lines of its daemon, each named by its log.
    fn logs(&self) -> String {
        let text = fs::read(self.folder.join(LOG)).unwrap_or_default();
        let text = Tail(&String::from_utf8_lossy(&text)).to_string();
        text.lines()
            .map(|line| format!("{LOG}: {line}\n"))
            .collect()
    }

    /// The whole environment of its processes: nothing of the caller's.
    fn env(&self) -> Env {
        let path = format!("{}:{TOOLS}", self.file("bin"));
        let set = [("HOME", self.folder.display().to_string()), ("PATH", path)];
        Env(set.map(|(name, value)| (name.into(), value.into())).into())
    }

    fn steps(&self) -> Result<(), Refusal> {
        let in_step = |step: &str, why: Refusal| Refusal::new(format!("{step}: {why}"));
        let base = self.first_commit().map_err(|why| in_step("store", why))?;
        let mut daemon = self.daemon().map_err(|why| in_step("daemon", why))?;
        self.plan(&base).map_err(|why| in_step("plan", why))?;
        self.gate().map_err(|why| in_step("gate", why))?;
        self.verdict().map_err(|why| in_step("verdict", why))?;
        self.ringer(&mut daemon)
            .map_err(|why| in_step("ringer", why))?;
        // Last: its answer takes five seconds, which the failure of another step need not wait for.
        self.wait().map_err(|why| in_step("wait", why))?;
        drop(daemon);
        Ok(())
    }

    /// Has the program lay its own samples over those of this version. One from before that call is tried with these.
    fn samples(&self) -> Result<(), Refusal> {
        if self.knows(&Samples::CALL)? {
            let folder = self.file(SAMPLES);
            self.asks(&[&Samples::CALL[..], &[&folder]].concat())?;
        }
        Ok(())
    }

    /// Whether the program names the command `call` among its own.
    fn knows(&self, call: &[&str]) -> Result<bool, Refusal> {
        Ok(CommandPath::is_listed(&self.asks(&["commands"])?, call))
    }

    /// What the program prints at `words`, asked by nobody of the staff.
    fn asks(&self, words: &[&str]) -> Result<String, Refusal> {
        let program = self.program.display().to_string();
        let words = [program]
            .into_iter()
            .chain(words.iter().map(|word| (*word).to_owned()));
        let ask = Command::new(words, CALL).cwd(&self.folder).env(self.env());
        let told = System::default().run(&ask).and_then(Done::checked)?;
        Ok(String::from_utf8_lossy(&told.stdout).into_owned())
    }

    /// The path of the sample `name`.
    fn sample(&self, name: &str) -> String {
        self.folder.join(SAMPLES).join(name).display().to_string()
    }

    /// What the sample `name` holds.
    fn read(&self, name: &str) -> Result<String, Refusal> {
        let file = self.sample(name);
        fs::read_to_string(&file).map_err(|e| Refusal::new(format!("{file}: {e}")))
    }

    /// Commits the store, which the daemon reads by its commits, and lays the gh, whose request stands on the company's main as
    /// the checkout that holds the program has it: that commit, for a task is pinned to a merged one.
    fn first_commit(&self) -> Result<String, Refusal> {
        let git = |folder: &Path, args: &[&str]| {
            let known = ["-c", "user.name=trial", "-c", "user.email=trial@localhost"];
            let git = Command::git(known.iter().chain(args), CALL)
                .cwd(folder)
                .env(self.env().real());
            System::default().run(&git).and_then(Done::checked)
        };
        let store = self.store();
        git(&store, &["init", "--quiet"])?;
        git(&store, &["add", "--all"])?;
        git(&store, &["commit", "--quiet", "--message", "staff"])?;
        let checkout = self.program.parent().unwrap_or(&self.program);
        let base = git(checkout, &["rev-parse", main_ref()])?.stdout;
        let base = String::from_utf8_lossy(&base).trim().to_owned();
        let gh = self.folder.join("bin/gh");
        let text = self.folder.join("gh.sh");
        let answers = match self.github {
            Some(answers) => answers.to_owned(),
            None => self.read(Samples::GITHUB)?,
        };
        fs::write(
            &text,
            format!("#!/bin/sh\nbase={base}\nhead={HEAD}\nlink={LINK}\n{answers}"),
        )
        .map_err(|e| Refusal::new(format!("{}: {e}", text.display())))?;
        // Linux starts no file that is open for writing, as one that this process writes is in each child that another of
        // its threads starts meanwhile.
        let [text, laid] = [&text, &gh].map(|path| path.display().to_string());
        let lay = ["/usr/bin/install", "-m", "755", &text, &laid].map(str::to_owned);
        System::default()
            .run(&Command::new(lay, CALL))
            .and_then(Done::checked)?;
        // macOS checks a new program at its first start. On a busy machine that can take longer than co waits for gh.
        let first = [
            gh.display().to_string(),
            "api".to_owned(),
            "repos/trial/trial".to_owned(),
        ];
        let first = Command::new(first, CALL)
            .cwd(&self.folder)
            .env(self.env().real());
        System::default().run(&first).and_then(Done::checked)?;
        Ok(base)
    }

    /// Starts its daemon over the store, whose log goes into the folder too, and waits until that serves.
    fn daemon(&self) -> Result<Running<'_>, Refusal> {
        let mut command = Process::new(&self.program);
        command
            .args(["daemon", "--tasks"])
            .arg(self.store())
            .arg(RINGS)
            .current_dir(&self.folder)
            .env_clear()
            .envs(self.env().0);
        let mut daemon = Running::start(
            "co daemon".to_owned(),
            command,
            &self.folder.join(LOG),
            &self.unwound,
        )?;
        daemon.until(&[SERVES])?;
        Ok(daemon)
    }

    /// The manager opens a task with one free row, and turns the gate on.
    fn plan(&self, base: &str) -> Result<(), Refusal> {
        let new = [
            "task",
            "new",
            "Trial",
            "--repo",
            "trial/trial",
            "--goal",
            "The new version keeps the flow of a task.",
            "--pin",
            base,
        ];
        self.passes(Who::Manager, &new, "")?;
        let plan = self
            .store()
            .join(TASK)
            .join("plan.md")
            .display()
            .to_string();
        let before = self.file("plan.before");
        fs::copy(&plan, &before).map_err(|e| Refusal::new(format!("{plan}: {e}")))?;
        let split = self.sample(Samples::SPLIT);
        let written = [
            "plan",
            TASK,
            "plan.md",
            "--base-file",
            &before,
            "--split-file",
            &split,
        ];
        let written = [&written[..], &["--body-file", "-"]].concat();
        self.passes(Who::Manager, &written, &self.read(Samples::PLAN)?)?;
        self.passes(Who::Manager, &["msg", "gate", "on"], "")?;
        Ok(())
    }

    /// A message ends its member's wait, and the member reads and answers it. A wait's first poll looks at the end of its
    /// time.
    fn wait(&self) -> Result<(), Refusal> {
        self.passes(Who::First, &["msg", "inbox"], "")?;
        let asked = self.asked(Who::First)?;
        self.passes(Who::First, &["msg", "wait", "--timeout", "1s"], "")?;
        self.reads(Who::First, &asked)?;
        self.answers(Who::First, &asked)
    }

    /// An unread message holds a take, and an unanswered one the end of a turn, but no link.
    fn gate(&self) -> Result<(), Refusal> {
        let asked = self.asked(Who::Second)?;
        let take = ["take", TASK, "D"];
        let refused = self.call(Who::Second, &take, "")?;
        let said = refused.told();
        if refused.code != Some(1) || !said.contains(&asked) {
            return Err(Refusal::new(format!(
                "a take with {asked} unread is not refused for it: {said}"
            )));
        }
        // The refusal showed the message, which counts as read with it or with the inbox.
        self.passes(Who::Second, &["msg", "inbox"], "")?;
        self.passes(Who::Second, &take, "")?;
        let link = [
            "pr", "link", TASK, LINK, "--head", HEAD, "--branch", "trial",
        ];
        self.passes(Who::Second, &link, "")?;
        let ended =
            self.call(Who::Second, &["hook", "stop"], &self.read(Samples::TURN)?)?;
        let held = Block::read(&ended.stdout);
        if !ended.succeeded() || held.is_none_or(|held| !held.reason.contains(&asked)) {
            return Err(Refusal::new(format!(
                "a turn ends with {asked} unanswered: {}",
                ended.told()
            )));
        }
        self.answers(Who::Second, &asked)
    }

    /// The member's verdict stands in the task.
    fn verdict(&self) -> Result<(), Refusal> {
        let review = self.sample(Samples::REVIEW);
        let verdict = ["verdict", TASK, LINK, "--sha", HEAD, "--findings", &review];
        self.passes(Who::Second, &verdict, "")?;
        let store = ReadStore::folder(self.store());
        let task = store.load(TASK).map_err(Refusal::of)?;
        let session = Who::Second.session();
        let given = task.verdicts().any(|given| {
            given.session == session
                && given.body.decision == Decision::Approve
                && given
                    .body
                    .sha
                    .as_ref()
                    .is_some_and(|sha| sha.as_str() == HEAD)
        });
        given.then_some(()).ok_or_else(|| {
            Refusal::new(format!(
                "{TASK} holds no approve of {} at {HEAD}",
                Who::Second.name()
            ))
        })
    }

    /// The ringer sees the message of a member that no wake reaches. The `daemon` says so
    /// in its log and nowhere else.
    fn ringer(&self, daemon: &mut Running<'_>) -> Result<(), Refusal> {
        let says = ["no wake reaches this member", Who::Second.name()];
        self.asked(Who::Second)?;
        daemon.until(&says).map(drop)
    }

    /// The manager's message to `who`: its id.
    fn asked(&self, who: Who) -> Result<String, Refusal> {
        let send = ["msg", "send", who.name(), "--ask", "--body-file", "-"];
        let home = Home::at(&self.folder);
        let id = StoreId::of(&self.store()).map_err(Refusal::of)?;
        let log = Messages::of(&home.state_dir(&id))?;
        self.passes(Who::Manager, &send, "Answer this.\n")?;
        log.last_of(&Who::Manager.session())
            .map(|id| id.to_string())
    }

    fn reads(&self, who: Who, message: &str) -> Result<(), Refusal> {
        let inbox = self.passes(who, &["msg", "inbox"], "")?;
        if inbox.contains(&format!("{message} from {}", Who::Manager.name())) {
            return Ok(());
        }
        Err(Refusal::new(format!(
            "the inbox of {} lacks {message}: {inbox}",
            who.name()
        )))
    }

    fn answers(&self, who: Who, message: &str) -> Result<(), Refusal> {
        let answer = [
            "msg",
            "send",
            Who::Manager.name(),
            "--re",
            message,
            "--body-file",
            "-",
        ];
        self.passes(who, &answer, "Answered.\n").map(drop)
    }

    /// What `co <args>` of `who` said, which must pass.
    fn passes(&self, who: Who, args: &[&str], input: &str) -> Result<String, Refusal> {
        let done = self.call(who, args, input)?;
        let said = done.told();
        if done.succeeded() {
            return Ok(said);
        }
        let (name, call) = (who.name(), args.join(" "));
        Err(Refusal::new(format!(
            "`co {call}` of {name} exited {:?}: {said}",
            done.code
        )))
    }

    /// Runs `co <args>` as a session of `who` does, `input` on its standard input.
    fn call(&self, who: Who, args: &[&str], input: &str) -> Result<Done, Refusal> {
        if let Some(signal) = self.unwound.caught() {
            return Err(Refusal::new(format!("ended by signal {signal}")));
        }
        let claude = self.claude.display().to_string();
        let session = [
            "/bin/sh",
            "-c",
            include_str!("trial/member.sh"),
            "sh",
            &claude,
        ];
        let argv = session.iter().chain(args).map(|arg| (*arg).to_owned());
        let mut env = self.env();
        env.0.insert("CO_STORE".into(), self.store().into());
        env.0.insert(HOST_SESSION.into(), who.session().into());
        let call = Command::new(argv, CALL)
            .cwd(&self.folder)
            .env(env)
            .input(input);
        Ok(System::default().run(&call)?)
    }
}

/// What a call said on both of its outputs.
pub(crate) trait Told {
    fn told(&self) -> String;
}

impl Told for Done {
    fn told(&self) -> String {
        format!("{}{}", String::from_utf8_lossy(&self.stdout), self.said())
    }
}

/// What a trial hears while it waits for a process.
enum Heard {
    /// A line of its log.
    Line(String),
    /// The end of its log.
    End,
    /// The signal that ends the trial.
    Signal(i32),
}

/// A process that runs beside the steps, ended when this drops.
pub(crate) struct Running<'a> {
    unwound: &'a Unwound,
    name: String,
    child: Child,
    /// Whether the end of its log was heard, which comes once.
    ended: bool,
    heard: Receiver<Heard>,
    says: mpsc::Sender<Heard>,
}

impl<'a> Running<'a> {
    /// Starts `command`, which a message calls `name`; what it says on its standard error goes into `log` too.
    pub(crate) fn start(
        name: String,
        mut command: Process,
        log: &Path,
        unwound: &'a Unwound,
    ) -> Result<Running<'a>, Refusal> {
        let failed = |e: io::Error| Refusal::new(format!("`{name}` did not start: {e}"));
        let mut kept = File::create(log).map_err(failed)?;
        let mut child = command
            .env("RUST_LOG", "info")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .start_alone()
            .map_err(failed)?;
        let (says, heard) = mpsc::channel();
        let log = child.stderr.take();
        let running = Running {
            unwound,
            child,
            ended: false,
            heard,
            says: says.clone(),
            name,
        };
        thread::spawn(move || {
            for line in log
                .into_iter()
                .flat_map(|log| BufReader::new(log).lines())
                .map_while(Result::ok)
            {
                // The log is for a reader of a trial that failed; the trial goes on without it.
                writeln!(kept, "{line}").ok();
                if says.send(Heard::Line(line)).is_err() {
                    return;
                }
            }
            says.send(Heard::End).ok();
        });
        Ok(running)
    }

    /// Its process.
    pub(crate) fn pid(&self) -> u32 {
        self.child.id()
    }

    /// Whether it ended by itself.
    pub(crate) fn has_ended(&mut self) -> bool {
        self.ended || matches!(self.child.try_wait(), Ok(Some(_)))
    }

    /// Waits for the line of its log that holds each of `words`: the lines that came by then, that one the last.
    pub(crate) fn until(&mut self, words: &[&str]) -> Result<Vec<String>, Refusal> {
        let mut lines = Vec::new();
        let why = match self.hears(FIRST, |line| {
            let heard = words.iter().all(|word| line.contains(word));
            lines.push(line);
            heard
        }) {
            Waited::Heard => return Ok(lines),
            Waited::Passed => format!("ran {FIRST:?}"),
            Waited::Ended => "ended".to_owned(),
            Waited::Signal(signal) => format!("is left, for signal {signal} came,"),
        };
        let (name, words) = (&self.name, words.join("…"));
        let last = lines
            .into_iter()
            .rfind(|line| Self::tells(line))
            .unwrap_or_default();
        Err(Refusal::new(format!(
            "`{name}` {why} before it said `{words}`; its last line: {last}"
        )))
    }

    /// Lets it run for `time`.
    pub(crate) fn runs(&mut self, time: Duration) -> Result<(), Refusal> {
        self.says(time, |_| false).map(drop)
    }

    /// Lets it run for `time`: the lines of its log that `takes` wants, each once.
    pub(crate) fn says(
        &mut self,
        time: Duration,
        takes: impl Fn(&str) -> bool,
    ) -> Result<BTreeSet<String>, Refusal> {
        let mut said = BTreeSet::new();
        let mut last = String::new();
        let why = match self.hears(time, |line| {
            if takes(&line) {
                said.insert(line.clone());
            }
            if Self::tells(&line) {
                last = line;
            }
            false
        }) {
            Waited::Heard | Waited::Passed => return Ok(said),
            Waited::Ended => "ended".to_owned(),
            Waited::Signal(signal) => format!("is left, for signal {signal} came,"),
        };
        Err(Refusal::new(format!(
            "`{}` {why} before {time:?} were over; its last line: {last}",
            self.name
        )))
    }

    /// Whether a line can be the reason of an end: settings that don't parse are told with an empty line at the end.
    fn tells(line: &str) -> bool {
        !line.trim().is_empty()
    }

    /// Hands each line of its log to `heard` until that takes one, or `time` is over.
    fn hears(&mut self, time: Duration, mut heard: impl FnMut(String) -> bool) -> Waited {
        let says = self.says.clone();
        let signal = self.unwound.notify(move |signal| {
            says.send(Heard::Signal(signal)).ok();
        });
        let began = Instant::now();
        let waited = loop {
            match self
                .heard
                .recv_timeout(time.saturating_sub(began.elapsed()))
            {
                Ok(Heard::Line(line)) => {
                    if heard(line) {
                        break Waited::Heard;
                    }
                }
                Ok(Heard::End) => {
                    self.ended = true;
                    break Waited::Ended;
                }
                Ok(Heard::Signal(signal)) => break Waited::Signal(signal),
                Err(_) => break Waited::Passed,
            }
        };
        drop(signal);
        waited
    }
}

/// How a wait on a process ended.
enum Waited {
    /// With a line that was waited for.
    Heard,
    /// Its time was over.
    Passed,
    /// The process ended.
    Ended,
    /// By the signal that ends the trial.
    Signal(i32),
}

impl Drop for Running<'_> {
    fn drop(&mut self) {
        // One that ended already takes no signal; one that closed its log alone ends by it.
        kill_process(Pid::from_child(&self.child), Signal::TERM).ok();
        let began = Instant::now();
        while !self.ended {
            match self.heard.recv_timeout(END.saturating_sub(began.elapsed())) {
                Ok(Heard::End) => self.ended = true,
                Ok(_) => {}
                Err(_) => {
                    self.child.kill().ok();
                    break;
                }
            }
        }
        self.child.wait().ok();
    }
}
