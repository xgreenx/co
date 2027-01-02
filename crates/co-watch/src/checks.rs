//! The checks duty: runs the checks that `build/checks.toml` names, each at its pace, and sends what one says. A check is
//! one of co's own, with the company's figures, or a program of the company's in `build/checks/`. A program that needs
//! Docker also waits until it answers.

mod daemon_cost;
mod deployed_image;
mod docker_disk;
mod docker_tests;
mod mcp_server;
mod role_pin;
mod same_copy;

use std::{
    collections::{
        BTreeMap,
        HashSet,
    },
    convert::Infallible,
    io,
    path::{
        Path,
        PathBuf,
    },
    sync::Arc,
    time::Duration,
};

use co_core::{
    Build,
    CommandRunner,
    ConfigError,
    Env,
    NotedPrograms,
    ProgramFile,
    RunError,
};
use co_docker::{
    Docker,
    DockerError,
};
use co_github::GitHub;
use co_messages::messages::record::Wake;
use jiff::{
    SignedDuration,
    Span,
    SpanRelativeTo,
    Timestamp,
};
use serde::{
    Deserialize,
    Serialize,
};

use crate::{
    day::DAY,
    diskspace::Room,
    dockerkeep::DockerHeard,
    duty::{
        Duty,
        News,
        RETRY,
        Tell,
    },
    ownprograms::{
        OwnPrograms,
        ProgramError,
    },
    tried::{
        PATIENCE,
        Tried,
        TryKey,
    },
};
use daemon_cost::{
    Judged,
    Looked,
};
use docker_disk::Passed;

pub use daemon_cost::{
    Costs,
    DaemonCost,
    OwnCosts,
    Worked,
};
pub use deployed_image::DeployedImage;
pub use docker_disk::DockerDisk;
pub use docker_tests::{
    DockerTests,
    LabelsNow,
    TestsError,
    TestsOf,
};
pub use mcp_server::{
    McpServer,
    McpServerError,
};
pub use role_pin::{
    RolePin,
    RolePinError,
};
pub use same_copy::SameCopy;

/// The table in the build folder.
const FILE: &str = "checks.toml";
/// How long a check has to end before it is stopped, where its row does not say.
const DEADLINE: Duration = Duration::from_secs(120);
/// How many characters of what a check prints are sent.
const LONGEST: usize = 4_000;

/// A row of `checks.toml`.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(try_from = "Written")]
pub struct Check {
    /// What its last run is recorded under, and its log lines name.
    pub name: String,
    /// What it does.
    pub work: Work,
    /// How long after a run the next one is due.
    pub every: Every,
    /// Who hears what it says, as `co msg send` addresses them.
    pub to: String,
}

/// What a check does.
#[derive(Clone, Debug, PartialEq)]
pub enum Work {
    /// Runs a program of the company's, and says what it prints.
    Run {
        /// The program, in `build/checks`.
        program: ProgramFile,
        /// What has to answer before it runs; none for one that runs once it is due.
        needs: Option<Needs>,
        /// How long it has to end before it is stopped, where its row says so.
        within: Option<Duration>,
    },
    /// Looks at what Docker keeps on its disk.
    DockerDisk(DockerDisk),
    /// Removes the containers that tests of closed tasks left.
    DockerTests(DockerTests),
    /// Looks at what the daemon itself costs.
    DaemonCost(DaemonCost),
    /// Looks whether the pin of the roles trails its branch.
    RolePin(RolePin),
    /// Looks whether a session gets an MCP server of this machine.
    McpServer(Box<McpServer>),
    /// Looks whether a deployment runs the newest image, and that one keeps up with its base.
    DeployedImage(Box<DeployedImage>),
    /// Looks whether a copy of files is the same as they are.
    SameCopy(SameCopy),
}

/// A row as it is written: `run`, or the key of one of co's own checks.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Written {
    name: String,
    run: Option<ProgramFile>,
    docker_disk: Option<DockerDisk>,
    docker_tests: Option<DockerTests>,
    daemon_cost: Option<DaemonCost>,
    role_pin: Option<RolePin>,
    mcp_server: Option<McpServer>,
    deployed_image: Option<DeployedImage>,
    same_copy: Option<SameCopy>,
    every: Every,
    needs: Option<Needs>,
    within: Option<Long>,
    to: String,
}

/// A row that names no one check.
#[derive(Debug, thiserror::Error)]
pub enum NoCheck {
    /// It names none, or more than one.
    #[error(
        "the check {0} has to hold exactly one of `run`, `docker_disk`, `docker_tests`, `daemon_cost`, `role_pin`, \
         `mcp_server`, `deployed_image` and `same_copy`"
    )]
    NotOne(String),
    /// It says what a check of co's own needs, which that check knows itself.
    #[error("the check {0}: `needs` goes with `run` alone")]
    Needs(String),
    /// It gives a check of co's own a time to end.
    #[error("the check {0}: `within` goes with `run` alone")]
    Within(String),
    /// Its program may still run when the next run is due.
    #[error("the check {0}: `within` has to be shorter than `every`")]
    Overlong(String),
}

impl TryFrom<Written> for Check {
    type Error = NoCheck;

    fn try_from(written: Written) -> Result<Check, NoCheck> {
        let Written {
            name,
            run,
            docker_disk,
            docker_tests,
            daemon_cost,
            role_pin,
            mcp_server,
            deployed_image,
            same_copy,
            every,
            needs,
            within,
            to,
        } = written;
        if run.is_none() && needs.is_some() {
            return Err(NoCheck::Needs(name));
        }
        if run.is_none() && within.is_some() {
            return Err(NoCheck::Within(name));
        }
        let within = within.map(|Long(within)| within);
        if within.is_some_and(|within| within >= every.whole()) {
            return Err(NoCheck::Overlong(name));
        }
        let works = [
            run.map(|program| Work::Run {
                program,
                needs,
                within,
            }),
            docker_disk.map(Work::DockerDisk),
            docker_tests.map(Work::DockerTests),
            daemon_cost.map(Work::DaemonCost),
            role_pin.map(Work::RolePin),
            mcp_server.map(Box::new).map(Work::McpServer),
            deployed_image.map(Box::new).map(Work::DeployedImage),
            same_copy.map(Work::SameCopy),
        ];
        let mut works = works.into_iter().flatten();
        let (Some(work), None) = (works.next(), works.next()) else {
            return Err(NoCheck::NotOne(name));
        };
        Ok(Check {
            name,
            work,
            every,
            to,
        })
    }
}

/// What a check that is due waits for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Needs {
    /// Docker, from its answer to a member's hold until its machine goes off.
    Docker,
}

/// A check's pace: `10m`, `1d`, a day being 24 hours.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(try_from = "String")]
pub struct Every(Duration);

impl Every {
    /// What is left of it at `now` for what last ran at `last`; none once the next run is due.
    pub(crate) fn left(self, last: Timestamp, now: Timestamp) -> Option<Duration> {
        let since = Duration::try_from(now.duration_since(last)).unwrap_or_default();
        self.0.checked_sub(since).filter(|left| !left.is_zero())
    }

    /// The whole of it.
    pub(crate) fn whole(self) -> Duration {
        self.0
    }
}

/// Text that is no pace.
#[derive(Debug, thiserror::Error)]
pub enum NoPace {
    /// It is no length of time.
    #[error(transparent)]
    Length(#[from] jiff::Error),
    /// It is under a minute, or negative.
    #[error("a check runs once a minute at most, not every {0}")]
    Short(String),
}

impl TryFrom<String> for Every {
    type Error = NoPace;

    fn try_from(text: String) -> Result<Every, NoPace> {
        let length = text
            .parse::<Span>()?
            .to_duration(SpanRelativeTo::days_are_24_hours())?;
        match Duration::try_from(length) {
            Ok(length) if length >= Duration::from_secs(60) => Ok(Every(length)),
            _ => Err(NoPace::Short(text)),
        }
    }
}

/// The time of a program that needs more than [`DEADLINE`].
#[derive(Clone, Copy, Deserialize)]
#[serde(try_from = "String")]
struct Long(Duration);

/// Text that is no such time.
#[derive(Debug, thiserror::Error)]
enum NotLong {
    /// It is no length of time.
    #[error("`within`: {0}")]
    Length(#[from] jiff::Error),
    /// Each program has as much without it.
    #[error("`within` is for a program that needs more than two minutes, not {0}")]
    Short(String),
}

impl TryFrom<String> for Long {
    type Error = NotLong;

    fn try_from(text: String) -> Result<Long, NotLong> {
        let length = text
            .parse::<Span>()?
            .to_duration(SpanRelativeTo::days_are_24_hours())?;
        match Duration::try_from(length) {
            Ok(length) if length > DEADLINE => Ok(Long(length)),
            _ => Err(NotLong::Short(text)),
        }
    }
}

/// `build/checks.toml`: its rows, and how much free disk co asks for.
#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct ChecksFile {
    #[serde(default)]
    check: Vec<Check>,
    #[serde(default)]
    room: Room,
}

/// Why `build/checks.toml` gave no checks.
#[derive(Debug, thiserror::Error)]
pub enum ChecksFileError {
    /// The file did not read or parse.
    #[error(transparent)]
    Config(#[from] ConfigError),
    /// Two checks share a name, and one's run would count as the other's.
    #[error("{FILE}: two checks are named {0}")]
    Twice(String),
}

impl Check {
    /// How long after the start of a run that failed the next one comes: a program that may run long waits its whole
    /// pace, since a shorter pause would be over before it was stopped.
    fn retry(&self) -> Duration {
        match self.is_long() {
            true => self.every.whole(),
            false => RETRY,
        }
    }

    /// How long it fails before its address hears of it: one that waits its whole pace is told at once.
    fn patience(&self) -> SignedDuration {
        match self.is_long() {
            true => SignedDuration::ZERO,
            false => PATIENCE,
        }
    }

    /// Whether its program may run longer than [`DEADLINE`].
    fn is_long(&self) -> bool {
        matches!(
            self.work,
            Work::Run {
                within: Some(_),
                ..
            }
        )
    }

    /// The checks of `checks.toml` in `build`; none where there is no such file.
    pub fn all(build: &Build) -> Result<Vec<Check>, ChecksFileError> {
        let file: ChecksFile = build.read_if_there(FILE)?.unwrap_or_default();
        let mut names = HashSet::new();
        match file.check.iter().find(|check| !names.insert(&check.name)) {
            Some(check) => Err(ChecksFileError::Twice(check.name.clone())),
            None => Ok(file.check),
        }
    }
}

impl Room {
    /// `[room]` of `checks.toml` in `build`; the defaults where there is no such file or table.
    pub fn in_build(build: &Build) -> Result<Room, ConfigError> {
        Ok(build
            .read_if_there::<ChecksFile>(FILE)?
            .unwrap_or_default()
            .room)
    }

    /// `[room]` of `checks.toml` in `build`; the defaults, said on `told`, where the file does not read. The file may be
    /// written for the version that is about to serve.
    pub fn for_update(build: &Build, told: &mut dyn io::Write) -> Room {
        Room::in_build(build).unwrap_or_else(|unread| {
            // An update goes on without its words too.
            writeln!(told, "the free disk asked for is the default: {unread}").ok();
            Room::default()
        })
    }
}

/// The duty over the company's checks.
pub struct Checks<R> {
    /// The checks, those with a long program last.
    checks: Vec<Check>,
    /// The programs that they run.
    programs: OwnPrograms,
    /// What starts them.
    runner: R,
    /// What is heard of Docker; none where nobody keeps its machine.
    docker: Option<DockerHeard>,
    /// What co's own checks look at.
    own: OwnChecks,
    /// When the next check is due, as the last pass saw it.
    next: Option<Timestamp>,
    /// The checks the last pass ran.
    tried: Vec<Tried>,
}

impl<R> Checks<R> {
    /// The duty that runs `checks` in the checkout `main` by `runner`, each program with little of `env`; co's own look at
    /// what `own` names.
    pub fn new(
        mut checks: Vec<Check>,
        main: PathBuf,
        runner: R,
        env: Env,
        own: OwnChecks,
    ) -> Checks<R> {
        checks.sort_by_key(Check::is_long);
        Checks {
            checks,
            programs: OwnPrograms::new(main, env),
            runner,
            docker: None,
            own,
            next: None,
            tried: Vec::new(),
        }
    }

    /// The duty with `docker` as what is heard of Docker. Without it, a check that needs Docker keeps to its pace alone.
    pub fn hearing(mut self, docker: Option<DockerHeard>) -> Checks<R> {
        self.docker = docker;
        self
    }

    /// Whether what `check` needs is there.
    fn met(&self, check: &Check) -> bool {
        match check.work {
            Work::Run {
                needs: Some(Needs::Docker),
                ..
            } => self.docker.as_ref().is_none_or(DockerHeard::answers),
            // It removes, so it runs in the daemon that keeps the machine alone, never in one over a copy of the store.
            Work::DockerTests(_) => {
                self.docker.as_ref().is_some_and(DockerHeard::answers)
            }
            Work::Run { needs: None, .. }
            | Work::DockerDisk(_)
            | Work::DaemonCost(_)
            | Work::RolePin(_)
            | Work::McpServer(_)
            | Work::DeployedImage(_)
            | Work::SameCopy(_) => true,
        }
    }
}

/// Why a check told nothing.
#[derive(Debug, thiserror::Error)]
enum CheckError {
    /// Its program gave no text.
    #[error(transparent)]
    Program(#[from] ProgramError),
    /// What one of co's own runs did not start, was stopped at its deadline, or ended with a failure.
    #[error(transparent)]
    Run(#[from] RunError),
    /// Docker answers, but not what it was asked.
    #[error(transparent)]
    Docker(#[from] DockerError),
    /// The containers of closed tasks could not be told.
    #[error(transparent)]
    Tests(#[from] TestsError),
    /// The daemon's own cost does not read.
    #[error("what the daemon costs: {0}")]
    Cost(io::Error),
    /// Whether the roles' pin trails could not be told.
    #[error(transparent)]
    RolePin(#[from] RolePinError),
    /// Whether a session gets the server could not be told.
    #[error(transparent)]
    McpServer(#[from] McpServerError),
}

/// What co's own checks look at.
pub struct OwnChecks {
    /// Whose tests leave containers.
    pub tests: TestsOf,
    /// What the daemon costs.
    pub costs: Box<dyn Costs>,
    /// The GitHub that holds what the company pins.
    pub github: Arc<dyn GitHub + Send>,
}

impl OwnChecks {
    /// The programs of the checks that run, as noted below the daemon's state folder `state`.
    pub fn programs(state: &Path) -> NotedPrograms {
        NotedPrograms::at(state.join("check-programs"))
    }
}

/// What a run of a check came to.
enum Found {
    /// What it says, empty for a run that tells nothing, and what is remembered of it.
    Said(String, Ran),
    /// It can't tell yet, and is due once so much time has passed.
    Later(Duration),
}

impl<R: CommandRunner> Checks<R> {
    /// What `check` finds at `now`, after its run `last`.
    fn found(
        &self,
        check: &Check,
        last: Option<Ran>,
        now: Timestamp,
    ) -> Result<Found, CheckError> {
        Ok(match &check.work {
            Work::Run {
                program, within, ..
            } => {
                let deadline = within.unwrap_or(DEADLINE);
                let text = self
                    .programs
                    .printed(&self.runner, program, &[], deadline)?;
                Found::Said(cut(&text), Ran::At(now))
            }
            Work::RolePin(pin) => Found::Said(
                pin.trailing(&self.programs.main, &*self.own.github)?,
                Ran::At(now),
            ),
            Work::McpServer(server) => {
                let home = self.own.tests.home.path();
                let text = server.lacking(
                    home,
                    &self.programs.main,
                    &self.runner,
                    &self.programs.env,
                )?;
                Found::Said(cut(&text), Ran::At(now))
            }
            Work::DeployedImage(image) => {
                let text =
                    image.wrong(&self.runner, &self.programs.env, &*self.own.github, now);
                Found::Said(cut(&text), Ran::At(now))
            }
            Work::SameCopy(copy) => {
                let home = self.own.tests.home.path();
                let text =
                    copy.differing(home, &self.runner, &self.programs.env, DEADLINE)?;
                Found::Said(cut(&text), Ran::At(now))
            }
            Work::DockerTests(tests) => {
                let text = tests.cleared(&self.own.tests, &self.runner, DEADLINE, now)?;
                Found::Said(cut(&text), Ran::At(now))
            }
            Work::DockerDisk(disk) => {
                let was_over = matches!(last, Some(Ran::Over { .. }));
                let docker = Docker::of_account(&self.runner);
                let (text, over) = match docker.space()? {
                    Some(space) if !was_over && disk.is_passed(space) => {
                        let kept = docker.kept()?;
                        let passed = Passed {
                            bar: *disk,
                            space,
                            kept,
                        };
                        (passed.to_string(), true)
                    }
                    Some(space) => (String::new(), disk.is_passed(space)),
                    // Docker is off: what was told stays told.
                    None => (String::new(), was_over),
                };
                let ran = match over {
                    true => Ran::Over { over: now },
                    false => Ran::At(now),
                };
                Found::Said(text, ran)
            }
            Work::DaemonCost(cost) => {
                let last = match last {
                    Some(Ran::Judged(last)) => Some(last),
                    Some(Ran::At(_) | Ran::Over { .. }) | None => None,
                };
                match cost
                    .judged(&*self.own.costs, last, now)
                    .map_err(CheckError::Cost)?
                {
                    Looked::Judged(text, judged) => {
                        Found::Said(text, Ran::Judged(judged))
                    }
                    Looked::Later(left) => Found::Later(left),
                }
            }
        })
    }
}

/// `text`, cut to [`LONGEST`].
fn cut(text: &str) -> String {
    match text.char_indices().nth(LONGEST) {
        Some((end, _)) => format!("{}\n… cut at {LONGEST} characters", &text[..end]),
        None => text.to_owned(),
    }
}

/// Each check's last run, by its name.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ChecksTold(BTreeMap<String, Ran>);

/// A check's last run.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
enum Ran {
    /// When it was, with nothing left to remember.
    At(Timestamp),
    /// When it was, with the bar it looks at passed, which is told already.
    Over {
        /// The moment.
        over: Timestamp,
    },
    /// How the daemon stood.
    Judged(Judged),
}

impl Ran {
    /// When it was.
    fn at(self) -> Timestamp {
        match self {
            Ran::At(at) | Ran::Over { over: at } => at,
            Ran::Judged(judged) => judged.judged,
        }
    }
}

impl<R: CommandRunner + Send + 'static> Duty for Checks<R> {
    /// The record `checks` is that of co 0.3.0, which reads times alone in it: under a name of its own, what this duty
    /// remembers of a bar stops no check of that version.
    const NAME: &'static str = "company-checks";
    const EVERY: Duration = DAY;
    /// The settings name who hears it; a word for a worker goes to a lead.
    const WAITS: bool = false;
    type Told = ChecksTold;
    type Error = Infallible;

    fn next(&self, _: Timestamp) -> Option<Timestamp> {
        self.next
    }

    /// Docker's answer to a hold: a check that needs it may be due.
    fn news(&self) -> io::Result<Option<Box<dyn News>>> {
        Ok(self.docker.as_ref().and_then(DockerHeard::news))
    }

    /// A check that fails is logged and tried again after [`Check::retry`]. One that Docker left while it ran stays due.
    fn pass(
        &mut self,
        told: &mut ChecksTold,
        now: Timestamp,
    ) -> Result<Vec<Tell>, Infallible> {
        told.0
            .retain(|name, _| self.checks.iter().any(|check| check.name == *name));
        let mut tells = Vec::new();
        let mut next = Duration::MAX;
        let mut tried = Vec::new();
        let before = told.clone();
        for check in &self.checks {
            let last = told.0.get(&check.name).copied();
            if let Some(left) = last.and_then(|ran| check.every.left(ran.at(), now)) {
                next = next.min(left);
                continue;
            }
            if !self.met(check) {
                // The news of it brings the next pass.
                continue;
            }
            if check.is_long() && !(tells.is_empty() && *told == before) {
                // What the others said and did is sent and stored at the end of a pass: this one starts after that.
                next = Duration::ZERO;
                break;
            }
            let ran = match self.found(check, last, now) {
                Ok(Found::Later(left)) => {
                    next = next.min(left);
                    continue;
                }
                Ok(Found::Said(text, ran)) => Ok((text, ran)),
                Err(error) => Err(error),
            };
            if let Err(CheckError::Program(ProgramError::Run(RunError::Left {
                ..
            }))) = &ran
            {
                // The daemon ends: the check stays due, and the next daemon runs it.
                break;
            }
            tried.push(Tried {
                key: TryKey::of("check", &check.name),
                what: format!("the check `{}`", check.name),
                to: check.to.clone(),
                patience: check.patience(),
                failed: ran.as_ref().err().map(ToString::to_string),
            });
            match ran {
                Ok((text, ran)) => {
                    // What it needs went while it ran: it stays due.
                    if self.met(check) {
                        told.0.insert(check.name.clone(), ran);
                        next = next.min(check.every.whole());
                    }
                    if !text.is_empty() {
                        tells.push(Tell::notice(&check.to, text, Wake::Now));
                    }
                }
                Err(error) => {
                    let retry = check.retry();
                    if check.is_long() && self.met(check) {
                        told.0.insert(check.name.clone(), Ran::At(now));
                    }
                    next = next.min(retry);
                    tracing::warn!(check = %check.name, %error, "co daemon: a check failed");
                }
            }
        }
        self.next = (next < Duration::MAX).then(|| now + next);
        self.tried = tried;
        Ok(tells)
    }

    fn tried(&self) -> &[Tried] {
        &self.tried
    }
}
