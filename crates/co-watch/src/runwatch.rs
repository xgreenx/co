//! Failed and recovered runs of the workflows `build/runs.toml` watches. Every [`RUN_WATCH`] the run watch reads each
//! row's runs and tells the row's address of each failed one once, quoting its jobs' failure annotations and the last
//! lines of each failing step. A held row tells a failure only when its text changed since the last one told, and the
//! first success after it. A run GitHub refused to start for billing also asks the managers whether the owner
//! lifts the block, once per outage: a later successful run re-arms the ask.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    convert::Infallible,
    fmt,
    str::FromStr,
    sync::{
        Arc,
        LazyLock,
    },
    time::Duration,
};

use co_core::{
    Build,
    CodePath as _,
    ConfigError,
    EveryLine,
    Live,
    MANAGER,
    Repo,
    Wording,
    company::OWNER,
    pattern,
};
use co_github::{
    Annotation,
    AnnotationLevel,
    Conclusion,
    Gate,
    GitHubError,
    JobAttempt,
    MainRow,
    NO_MACHINE,
    Tested,
    WorkflowRun,
    github::GitHub,
};
use co_run::{
    NamedTests,
    Runners,
};
use co_store::called::called;
use jiff::Timestamp;
use regex::{
    Captures,
    Regex,
};
use serde::{
    Deserialize,
    Serialize,
    de::IgnoredAny,
};

use crate::{
    duty::{
        Duty,
        ON_CALL,
        Tell,
    },
    listed::FirstFew,
    quote::Quote,
    tried::{
        Tried,
        Tries,
        TryKey,
    },
    watched::WatchedRows,
};
use co_messages::messages::record::Wake;

/// How often the runs are read: a refused scheduled run reaches its address well within the hour.
pub const RUN_WATCH: Duration = Duration::from_secs(900);
/// The conclusions of a run that failed by itself: one cancelled or held for an action turns a pull request red, as
/// [`Conclusion::failed`] says, and tells nobody here.
const FAILED: [Conclusion; 3] = [
    Conclusion::Failure,
    Conclusion::TimedOut,
    Conclusion::StartupFailure,
];
/// The output lines quoted from the end of each failing step, and from all of a run's failing steps.
const STEP_LINES: usize = 5;
const RUN_LINES: usize = 20;
/// How many failed tests a notice names.
const TESTS: usize = 5;
/// What a held row's failure adds: its alert holds over several runs and has no task yet.
/// A job log line's timestamp prefix, as GitHub writes it.
static STAMP: LazyLock<Regex> = pattern!(r"^\x{feff}?\d{4}-\d\d-\d\dT[\d:.]+Z ?");
// The patterns below read a job's log, which is text alone: GitHub's annotations name a failed step, and neither its tests nor
// its crates.
/// A test's end as nextest prints it, `FAIL [   0.006s] (12/80) crate::binary module::test`: its status, its crate, its
/// binary and its name. `[> 60.000s]` is of a test that goes on. Only what a crate, a binary and a path of modules hold:
/// a pull request's own test prints what it likes, and a name goes into a message.
static RESULT: LazyLock<Regex> = pattern!(
    r"^\s*([A-Z][A-Z0-9 +-]*?) \[ *[\d.]+s\] (?:\([\d/ ]+\) )?([\w-]+)(?:::([\w/-]+))? ([\w:]+)$"
);
/// A failed test as cargo's own runner prints it, `test module::test ... FAILED`; and the page clippy names for a lint,
/// `…/index.html#lint`.
static FAILURE: LazyLock<Regex> =
    pattern!(r"^test ([\w:]+) \.\.\. FAILED$|/rust-clippy/\S*index\.html#(\w+)$");
/// The statuses of a test that passed; one that leaves a process behind passes too.
const PASSED: [&str; 2] = ["PASS", "LEAK"];
/// A failed page test as Playwright lists it, `  1) [browser] › file:line:column › title`. Its title is free text.
static PAGE_FAILURE: LazyLock<Regex> =
    pattern!(r"^\s+\d+\) \[([\w -]+)\] › ([\w./-]+\.[cm]?[jt]sx?)(:\d+):\d+ › ");
/// A crate cargo gave up on, as its last line of it names it.
static UNBUILT: LazyLock<Regex> = pattern!(r"^error: could not compile `([\w-]+)`");
/// The compiler's or cargo's line of an error, and the place that the compiler names under it.
static ERROR: LazyLock<Regex> = pattern!(r"^error(?:\[E\d+\])?: .");
static ERROR_PLACE: LazyLock<Regex> = pattern!(r"^\s*--> (\S+:\d+:\d+)$");
/// A test that panicked, and where; its words stand below.
static PANIC: LazyLock<Regex> =
    pattern!(r"^\s*thread '([^']+)' (?:\(\d+\) )?panicked at (\S+:\d+:\d+):$");
/// How GitHub's runner ends the log of a job.
const LAST_LINE: Wording = Wording::new(
    "Cleaning up orphan processes",
    "GitHub tells a job as completed while its log may still lack the last lines",
);
/// What stands under the words of a program's first panic.
const BACKTRACE_NOTE: Wording = Wording::new(
    "note: run with `RUST_BACKTRACE=",
    "a panic's own words end above it, and a log is text alone",
);
/// How many lines below an error or a panic are searched for its place and its words.
const UNDER: usize = 8;
/// How many lines below the first one a failed place keeps.
const BELOW: usize = 8;
/// How many of its last lines stand for a log that names no place.
const LAST: usize = 5;
/// The longest name or line taken from a log, in bytes.
const NAME: usize = 200;
/// The colour codes a step printed.
pub(crate) static COLOUR: LazyLock<Regex> = pattern!(r"\x1b\[[0-9;]*[A-Za-z]");
/// What a held row compares between failures: a count that moved is the same alert.
static DIGITS: LazyLock<Regex> = pattern!(r"\d+");

/// A row of `build/runs.toml`: one repository's workflow files whose runs of one event are read, and the address told
/// of a failed one.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Watched {
    /// The repository.
    pub repo: Repo,
    /// The workflow files, by file name.
    pub workflows: Vec<String>,
    /// The event whose runs are read, such as `schedule`.
    pub event: String,
    /// The address told, as `co msg send` takes it.
    pub to: String,
    /// The runs list's branch filter; empty reads every branch.
    #[serde(default)]
    pub branch: String,
    /// Tells a failure only when its text changed since the last one told, and the first success after it.
    #[serde(default)]
    pub held: bool,
    /// The job that passes when the workflow's tests did, which then tells how a run ended; none where the run's own
    /// conclusion does.
    #[serde(default)]
    pub gate: Option<String>,
}

/// `build/runs.toml`: its `[[watch]]` rows, the workflows whose runs a manager's `co run stop` ends, and its `[[main]]`
/// rows as `M`, [`IgnoredAny`] where nobody asks for them.
#[derive(Default, Deserialize)]
struct RunsFile<M = IgnoredAny> {
    #[serde(default)]
    watch: Vec<Watched>,
    #[serde(default)]
    stops: Vec<Stops>,
    #[serde(default = "Vec::new")]
    main: Vec<M>,
}

impl WatchedRows {
    /// Those in `build`, by one read of the file; none where there is no such file.
    pub fn of(build: &Build) -> Result<WatchedRows, RunsFileError> {
        let Some(file) = build.read_if_there::<RunsFile<MainRow>>(WatchedRows::FILE)?
        else {
            return Ok(WatchedRows::default());
        };
        Ok(WatchedRows {
            runs: Watched::judged(file.watch)?,
            mains: MainRow::judged(file.main)?,
            stops: Stops::named(file.stops),
            runners: Runners::readable(build),
        })
    }
}

/// A row of `[[stops]]`: the workflows of a repository, by file name, whose runs a manager's `co run stop` ends.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Stops {
    repo: Repo,
    workflows: Vec<String>,
}

impl Stops {
    /// The workflows that `rows` name, by repository and file name.
    fn named(rows: Vec<Stops>) -> BTreeSet<(Repo, String)> {
        let named = rows.into_iter().flat_map(|row| {
            let repo = row.repo;
            row.workflows
                .into_iter()
                .map(move |workflow| (repo.clone(), workflow))
        });
        named.collect()
    }
}

/// Why `build/runs.toml` gave no rows.
#[derive(Debug, thiserror::Error)]
pub enum RunsFileError {
    /// The file did not read or parse.
    #[error(transparent)]
    Config(#[from] ConfigError),
    /// A `workflow_run` row filters by branch or is held. Such a run runs on the default branch, so every run, a
    /// branch's Preview too, reports that branch: a filter keeps everything, and a held row would read a Preview's
    /// success as the branch passing again.
    #[error(
        "{}: the workflow_run row of {repo} names a branch or is held, and its runs all report the default branch",
        WatchedRows::FILE
    )]
    WorkflowRunFiltered {
        /// The row's repository.
        repo: Repo,
    },
}

impl Watched {
    /// The workflows, by repository and file name, that `[[stops]]` of `runs.toml` in `build` names, whose runs a
    /// manager's `co run stop` ends; none where it names none.
    pub fn stops(build: &Build) -> Result<BTreeSet<(Repo, String)>, ConfigError> {
        let file: RunsFile = build.read_if_there(WatchedRows::FILE)?.unwrap_or_default();
        Ok(Stops::named(file.stops))
    }

    /// The `[[watch]]` rows of `runs.toml` in `build`; none where there is no such file.
    pub fn all(build: &Build) -> Result<Vec<Watched>, RunsFileError> {
        let file: RunsFile = build.read_if_there(WatchedRows::FILE)?.unwrap_or_default();
        Watched::judged(file.watch)
    }

    /// `rows`, refused where one of `workflow_run` filters by branch or is held.
    fn judged(rows: Vec<Watched>) -> Result<Vec<Watched>, RunsFileError> {
        match rows.iter().find(|row| {
            row.event == "workflow_run" && (!row.branch.is_empty() || row.held)
        }) {
            Some(row) => Err(RunsFileError::WorkflowRunFiltered {
                repo: row.repo.clone(),
            }),
            None => Ok(rows),
        }
    }

    /// What the runs of one of the row's workflows are recorded under, within its repository.
    pub fn key(&self, workflow: &str) -> RunKey {
        RunKey {
            workflow: workflow.to_owned(),
            event: self.event.clone(),
        }
    }

    /// How a notice names one of its runs: `A push run of site.yml on main in acme/site`.
    fn names(&self, run: &WorkflowRun) -> String {
        let on = match self.branch() {
            Some(branch) => format!(" on {branch}"),
            None => String::new(),
        };
        format!(
            "A {} run of {}{on} in {}",
            self.event, run.workflow, self.repo
        )
    }

    /// How a message names the runs it watches: `the push runs on main in acme/site that on-call hears of`. It names no
    /// workflow file, so a file that is renamed in the settings mends what failed.
    fn runs(&self) -> String {
        let on = match self.branch() {
            Some(branch) => format!(" on {branch}"),
            None => String::new(),
        };
        format!(
            "the {} runs{on} in {} that {} hears of",
            self.event, self.repo, self.to
        )
    }

    /// What the watch knows the read of them by. No branch has the name `*`.
    fn tries(&self) -> TryKey {
        let branch = self.branch().unwrap_or("*");
        let Watched {
            repo, event, to, ..
        } = self;
        TryKey::of("runs", format_args!("{repo} {event} {branch} {to}"))
    }

    /// The runs list's branch filter.
    fn branch(&self) -> Option<&str> {
        Some(self.branch.as_str()).filter(|branch| !branch.is_empty())
    }
}

/// A workflow file and the event its read runs come from: `live.yml:schedule`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct RunKey {
    workflow: String,
    event: String,
}

impl fmt::Display for RunKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.workflow, self.event)
    }
}

impl FromStr for RunKey {
    type Err = String;

    fn from_str(text: &str) -> Result<RunKey, String> {
        match text.rsplit_once(':') {
            Some((workflow, event)) if !workflow.is_empty() && !event.is_empty() => {
                Ok(RunKey {
                    workflow: workflow.to_owned(),
                    event: event.to_owned(),
                })
            }
            _ => Err(format!("{text:?} is no workflow file and event")),
        }
    }
}

co_core::as_text!(RunKey);

/// One attempt of a run: GitHub keeps a run's id across its re-runs.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(from = "Recorded", into = "Recorded")]
pub struct Attempt {
    run: u64,
    attempt: u64,
}

impl Attempt {
    /// The attempt a listed run is at.
    fn of(run: &WorkflowRun) -> Attempt {
        Attempt {
            run: run.id,
            attempt: run.attempt,
        }
    }
}

/// An attempt as the record writes it: a run's id alone for its first attempt, else `[id, attempt]`.
#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum Recorded {
    First(u64),
    Later([u64; 2]),
}

impl From<Recorded> for Attempt {
    fn from(recorded: Recorded) -> Attempt {
        match recorded {
            Recorded::First(run) => Attempt { run, attempt: 1 },
            Recorded::Later([run, attempt]) => Attempt { run, attempt },
        }
    }
}

impl From<Attempt> for Recorded {
    fn from(attempt: Attempt) -> Recorded {
        match attempt.attempt {
            1 => Recorded::First(attempt.run),
            later => Recorded::Later([attempt.run, later]),
        }
    }
}

/// When a run started, or none, which the record writes as `""`.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize,
)]
#[serde(try_from = "String", into = "String")]
pub struct Start(Option<Timestamp>);

impl Start {
    /// When `run`'s latest attempt started.
    fn of(run: &WorkflowRun) -> Start {
        Start(Some(Timestamp::from(run.started)))
    }

    /// Whether it names a start.
    fn is_set(self) -> bool {
        self.0.is_some()
    }
}

impl TryFrom<String> for Start {
    type Error = jiff::Error;

    fn try_from(text: String) -> Result<Start, jiff::Error> {
        match text.as_str() {
            "" => Ok(Start(None)),
            moment => moment.parse().map(|at| Start(Some(at))),
        }
    }
}

impl From<Start> for String {
    fn from(start: Start) -> String {
        start.0.map(|at| at.to_string()).unwrap_or_default()
    }
}

/// What a held workflow last told, empty once it passed again, and the start of the newest run that decided it: a
/// run that started earlier and completed later changes nothing.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Held {
    /// The alert told last, digits masked; empty once the workflow passed again.
    pub alert: String,
    /// The start of the run that decided it.
    pub at: Start,
}

/// What the run watch keeps between passes, by repository.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunsTold {
    /// Each run attempt counted as told, by workflow and event: every completed run of a held row or one with a gate,
    /// another row's failed ones.
    #[serde(default)]
    pub runs: BTreeMap<Repo, BTreeMap<RunKey, BTreeSet<Attempt>>>,
    /// The start of the run whose billing block was last asked about; none once a later run succeeded.
    #[serde(default)]
    pub asked: BTreeMap<Repo, Start>,
    /// The alert a held row last told, by workflow and event.
    #[serde(default)]
    pub alerts: BTreeMap<Repo, BTreeMap<RunKey, Held>>,
}

/// The GitHub reads a run watch makes.
pub trait RunReads {
    /// The newest runs of a workflow file that `event` started, on `branch` where named, newest first.
    fn runs(
        &self,
        repo: &Repo,
        workflow: &str,
        event: &str,
        branch: Option<&str>,
    ) -> Result<Vec<WorkflowRun>, GitHubError>;
    /// Every attempt at each job of a run.
    fn job_attempts(&self, repo: &Repo, run: u64)
    -> Result<Vec<JobAttempt>, GitHubError>;
    /// The id of each job of a run's latest attempt.
    fn run_jobs(&self, repo: &Repo, run: u64) -> Result<Vec<u64>, GitHubError>;
    /// The annotations of a job's check run.
    fn annotations(&self, repo: &Repo, job: u64) -> Result<Vec<Annotation>, GitHubError>;
    /// A job's log, each line led by its timestamp.
    fn job_log(&self, repo: &Repo, job: u64) -> Result<String, GitHubError>;
}

/// GitHub shared with the daemon's other readers, through its `gh`.
impl<G: GitHub + ?Sized> RunReads for Arc<G> {
    fn runs(
        &self,
        repo: &Repo,
        workflow: &str,
        event: &str,
        branch: Option<&str>,
    ) -> Result<Vec<WorkflowRun>, GitHubError> {
        GitHub::runs(&**self, repo, workflow, event, branch)
    }

    fn job_attempts(
        &self,
        repo: &Repo,
        run: u64,
    ) -> Result<Vec<JobAttempt>, GitHubError> {
        GitHub::job_attempts(&**self, repo, run)
    }

    fn run_jobs(&self, repo: &Repo, run: u64) -> Result<Vec<u64>, GitHubError> {
        GitHub::run_jobs(&**self, repo, run)
    }

    fn annotations(&self, repo: &Repo, job: u64) -> Result<Vec<Annotation>, GitHubError> {
        GitHub::annotations(&**self, repo, job)
    }

    fn job_log(&self, repo: &Repo, job: u64) -> Result<String, GitHubError> {
        GitHub::job_log(&**self, repo, job)
    }
}

/// What failed in a job.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Failure {
    /// A test, by name: the same code can fail it once and pass it next.
    Test(String),
    /// A lint, a crate that does not compile, or a job whose log names nothing.
    Check(String),
}

impl Failure {
    /// Whether it names one test, and not a file of them, as some runners do.
    pub fn is_one_test(&self) -> bool {
        match self {
            Failure::Test(name) => name.code_language().is_none(),
            Failure::Check(_) => false,
        }
    }
}

impl fmt::Display for Failure {
    /// Its name.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (Failure::Test(name) | Failure::Check(name)) = self;
        f.write_str(name)
    }
}

/// How one test ended.
struct TestEnd {
    package: String,
    /// Its test program; none for the crate's own.
    suite: Option<String>,
    name: String,
    passed: bool,
}

impl TestEnd {
    /// The end that a log line without its stamp and colours tells of.
    fn of(line: &str) -> Option<TestEnd> {
        let found = RESULT.captures(line)?;
        Some(TestEnd {
            package: found[2].to_owned(),
            suite: found.get(3).map(|suite| suite.as_str().to_owned()),
            name: found[4].to_owned(),
            passed: PASSED.contains(&&found[1]),
        })
    }

    /// Whether `named` picks it.
    fn is_of(&self, named: &NamedTests) -> bool {
        let suite = |asked: &String| self.suite.as_ref() == Some(asked);
        (named.packages.is_empty() || named.packages.contains(&self.package))
            && (named.suites.is_empty() || named.suites.iter().any(suite))
            && (named.names.is_empty()
                || named.names.iter().any(|part| self.name.contains(part)))
    }
}

impl fmt::Display for TestEnd {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.package)?;
        if let Some(suite) = &self.suite {
            write!(f, "::{suite}")?;
        }
        write!(f, " {}", self.name)
    }
}

/// The results of the tests a command picks, each as `engine::suite turns::first`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Results {
    /// Those that passed.
    pub passed: BTreeSet<String>,
    /// Those that did not.
    pub failed: BTreeSet<String>,
}

impl fmt::Display for Results {
    /// As cargo's own runner ends a log, by which [`Runners`](co_run::Runners) counts the tests and [`JobLog`] names the failed ones.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for test in &self.failed {
            let name = test.split_once(' ').map_or(test.as_str(), |(_, name)| name);
            writeln!(f, "test {name} ... FAILED")?;
        }
        let word = if self.failed.is_empty() {
            "ok"
        } else {
            "FAILED"
        };
        let [passed, failed] = [&self.passed, &self.failed].map(BTreeSet::len);
        write!(f, "test result: {word}. {passed} passed; {failed} failed;")
    }
}

/// What failed at one place of a log.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FailedPlace {
    /// Where it is and what is wrong there; the name alone of a test whose place the log lacks.
    pub line: String,
    /// The lines under it that say more, such as the two sides of a comparison: [`BELOW`] at most, then how many more follow.
    pub below: Vec<String>,
}

impl FailedPlace {
    /// `line`, with those of `below` that say something.
    fn of<'l>(line: String, below: impl Iterator<Item = &'l String>) -> FailedPlace {
        // The compiler draws an empty margin around the code that it quotes.
        let mut says = below.filter(|line| line.trim() != "|");
        let mut kept: Vec<String> = says
            .by_ref()
            .take(BELOW)
            .map(|line| JobLog::short(line.trim_end().to_owned()))
            .collect();
        let cut = says.count();
        if cut > 0 {
            kept.push(format!("… and {cut} more"));
        }
        FailedPlace {
            line: JobLog::short(line),
            below: kept,
        }
    }
}

impl From<String> for FailedPlace {
    /// One of which nothing more is told.
    fn from(line: String) -> FailedPlace {
        FailedPlace {
            line,
            below: Vec::new(),
        }
    }
}

/// A job log: the output of each of its steps between GitHub's own lines.
pub struct JobLog<'a>(pub &'a str);

impl JobLog<'_> {
    /// Its lines without GitHub's timestamps and colour codes.
    fn lines(&self) -> impl Iterator<Item = String> {
        let lines = self.0.every_line().into_iter();
        lines.map(|raw| COLOUR.replace_all(&STAMP.replace(raw, ""), "").into_owned())
    }

    /// What failed, by name: the tests and lints, or, where it names none, the crates that do not compile. A page's test
    /// is named by its browser and file, and one of another program as `runners` say. None longer than [`NAME`].
    pub fn failures(&self, runners: &Runners) -> BTreeSet<Failure> {
        self.failures_with(runners, |page| format!("{} in {}", &page[2], &page[1]))
    }

    /// The tests that failed, by name; a page's also by its line, `tests/map.spec.ts:26 in android`.
    pub fn failed_tests(&self, runners: &Runners) -> BTreeSet<String> {
        let page =
            |page: &Captures<'_>| format!("{}{} in {}", &page[2], &page[3], &page[1]);
        self.failures_with(runners, page)
            .into_iter()
            .filter_map(|failure| match failure {
                Failure::Test(name) => Some(name),
                Failure::Check(_) => None,
            })
            .collect()
    }

    /// What failed, each with its place and the lines under it: the compiler's errors, the tests that panicked, and the other
    /// failed tests by name; where it holds none of them, its last lines.
    pub fn places(&self, runners: &Runners) -> Vec<FailedPlace> {
        let lines: Vec<String> = self.lines().collect();
        let mut places: Vec<FailedPlace> = Vec::new();
        let mut panicked = BTreeSet::new();
        let mut add = |place: FailedPlace| {
            // A crate's code and its tests are two builds, which name one place twice.
            if places.iter().all(|had| had.line != place.line) {
                places.push(place);
            }
        };
        for (at, line) in lines.iter().enumerate() {
            let after = &lines[at + 1..];
            let below = after.iter().take(UNDER);
            let says = |line: &&String| {
                !line.trim().is_empty() && !ERROR.is_match(line) && !PANIC.is_match(line)
            };
            if ERROR.is_match(line) {
                let mut below = below.take_while(|line| !ERROR.is_match(line));
                if let Some(found) = below.find_map(|line| ERROR_PLACE.captures(line)) {
                    let quoted = after.iter().take_while(says);
                    let quoted = quoted.filter(|line| !ERROR_PLACE.is_match(line));
                    add(FailedPlace::of(format!("{} {line}", &found[1]), quoted));
                }
            } else if let Some(found) = PANIC.captures(line) {
                let why = below
                    .clone()
                    .position(|line| !line.trim().is_empty())
                    .unwrap_or_default();
                let words = after.get(why).map_or("", |line| line.trim());
                let rest = after.iter().skip(why + 1).take_while(says);
                let rest = rest.take_while(|line| !BACKTRACE_NOTE.is_in(line));
                panicked.insert(found[1].to_owned());
                let line = format!("{} {}: {words}", &found[2], &found[1]);
                add(FailedPlace::of(line, rest));
            }
        }
        let named = self.failed_tests(runners).into_iter();
        for test in named.filter(|test| !panicked.iter().any(|name| test.contains(name)))
        {
            add(JobLog::short(test).into());
        }
        if places.is_empty() {
            let said = lines.iter().filter(|line| !line.trim().is_empty());
            let last: Vec<&String> = said.rev().take(LAST).collect();
            let last = last.into_iter().rev().cloned();
            places.extend(last.map(|line| JobLog::short(line).into()));
        }
        places
    }

    /// The last line that says anything; none of an empty log.
    pub fn last_line(&self) -> Option<String> {
        self.lines()
            .filter(|line| !line.trim().is_empty())
            .last()
            .map(JobLog::short)
    }

    /// `line` as a message has room for it.
    fn short(mut line: String) -> String {
        line.retain(|c| !c.is_control());
        line.truncate(line.floor_char_boundary(NAME));
        line
    }

    /// The failures, each of a page's tests named by `page` from what [`PAGE_FAILURE`] captured.
    fn failures_with(
        &self,
        runners: &Runners,
        page: impl Fn(&Captures<'_>) -> String,
    ) -> BTreeSet<Failure> {
        let (mut failures, mut unbuilt) = (BTreeSet::new(), BTreeSet::new());
        for line in self.lines() {
            if let Some(end) = TestEnd::of(&line) {
                if !end.passed {
                    failures.insert(Failure::Test(end.to_string()));
                }
            } else if let Some(found) = FAILURE.captures(&line) {
                let test = found
                    .get(1)
                    .map(|name| Failure::Test(name.as_str().to_owned()));
                let lint = found
                    .get(2)
                    .map(|name| Failure::Check(name.as_str().to_owned()));
                failures.extend(test.or(lint));
            } else if let Some(found) = PAGE_FAILURE.captures(&line) {
                failures.insert(Failure::Test(page(&found)));
            } else if let Some(found) = UNBUILT.captures(&line) {
                unbuilt.insert(Failure::Check(format!("{} does not compile", &found[1])));
            } else if let Some(name) = runners.failed(&line) {
                let name = name.chars().filter(|c| !c.is_control()).collect();
                failures.insert(Failure::Test(name));
            }
        }
        for names in [&mut failures, &mut unbuilt] {
            names.retain(|failure| match failure {
                Failure::Test(name) | Failure::Check(name) => name.len() <= NAME,
            });
        }
        if failures.is_empty() {
            unbuilt
        } else {
            failures
        }
    }

    /// Whether its last line is the one with which GitHub's runner ends a job.
    pub fn is_whole(&self) -> bool {
        let last = self.0.trim_end().lines().next_back();
        last.is_some_and(|line| LAST_LINE.is_in(line))
    }

    /// How the tests that `named` picks ended; none where a crate, a suite or a name of it has no test here, since the
    /// job never ran what it means.
    pub fn results(&self, named: &NamedTests) -> Option<Results> {
        let ends = self.lines().filter_map(|line| TestEnd::of(&line));
        let ends: Vec<TestEnd> = ends.filter(|end| end.is_of(named)).collect();
        let seen = named
            .packages
            .iter()
            .all(|asked| ends.iter().any(|end| end.package == *asked))
            && named
                .suites
                .iter()
                .all(|asked| ends.iter().any(|end| end.suite.as_ref() == Some(asked)))
            && named
                .names
                .iter()
                .all(|asked| ends.iter().any(|end| end.name.contains(asked)));
        if !seen || ends.is_empty() {
            return None;
        }
        let (passed, failed): (Vec<_>, Vec<_>) = ends.iter().partition(|end| end.passed);
        // A summary at the end names a failed test again.
        let once = |ends: Vec<&TestEnd>| {
            ends.into_iter()
                .map(TestEnd::to_string)
                .collect::<BTreeSet<_>>()
        };
        Some(Results {
            passed: once(passed),
            failed: once(failed),
        })
    }

    /// The last [`STEP_LINES`] output lines of each step that ended in `##[error]`, without GitHub's timestamps,
    /// colour codes and its own `##[…]` lines.
    pub fn failing_lines(&self) -> Vec<String> {
        let (mut lines, mut step) = (Vec::new(), Vec::<String>::new());
        let (mut header, mut failed) = (false, false);
        for line in self.lines() {
            if line.starts_with("##[group]Run ") {
                (step, header, failed) = (Vec::new(), true, false);
            } else if line.starts_with("##[error]") {
                if !failed {
                    lines.extend(
                        step.iter()
                            .skip(step.len().saturating_sub(STEP_LINES))
                            .cloned(),
                    );
                }
                failed = true;
            } else if line == "##[endgroup]" && header {
                // The step's header (its command, shell and env) ends; its output follows, groups of its own included.
                (step, header) = (Vec::new(), false);
            } else if !line.starts_with("##[") && !failed && !line.trim().is_empty() {
                step.push(line);
            }
        }
        lines
    }
}

/// How a completed run ended.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Ended {
    Passed,
    Failed,
    /// Its tests got no machine.
    Untested,
    /// None of these, such as a run a newer push cancelled.
    Otherwise,
}

/// How a listed run ended, read from its conclusion.
trait Concluded {
    /// Whether it completed, whatever its conclusion.
    fn completed(&self) -> bool;
    /// Whether it failed.
    fn failed(&self) -> bool;
    /// Whether it succeeded.
    fn succeeded(&self) -> bool;
    /// How it ended.
    fn ended(&self) -> Ended;
}

impl Concluded for WorkflowRun {
    fn completed(&self) -> bool {
        self.conclusion.is_some()
    }

    fn failed(&self) -> bool {
        self.conclusion
            .as_ref()
            .is_some_and(|conclusion| FAILED.contains(conclusion))
    }

    fn succeeded(&self) -> bool {
        self.conclusion == Some(Conclusion::Success)
    }

    fn ended(&self) -> Ended {
        match (self.succeeded(), self.failed()) {
            (true, _) => Ended::Passed,
            (_, true) => Ended::Failed,
            _ => Ended::Otherwise,
        }
    }
}

/// A failed run of a watched workflow, its jobs' failure annotations, the last lines of its failing steps, and
/// whether it asks the managers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FailedRun {
    /// The row that watches it.
    pub watched: Watched,
    /// The run.
    pub run: WorkflowRun,
    /// Its jobs' failure annotations.
    pub annotations: Vec<String>,
    /// The tests that its failing jobs name.
    pub tests: BTreeSet<String>,
    /// The last lines of its failing steps.
    pub lines: Vec<String>,
    /// Whether it asks the managers about a billing block.
    pub asks: bool,
}

impl FailedRun {
    /// Whether an annotation names the account's billing.
    pub fn billing(&self) -> bool {
        self.annotations
            .iter()
            .any(|annotation| Annotation::billing(annotation))
    }

    /// What a held row compares with the last failure it told: the quoted text with each digit run masked.
    pub fn alert(&self) -> String {
        let said: Vec<&str> = self
            .annotations
            .iter()
            .chain(&self.tests)
            .chain(&self.lines)
            .map(String::as_str)
            .collect();
        DIGITS.replace_all(&said.join("\n"), "#").into_owned()
    }

    /// The notice to the row's address.
    pub fn text(&self) -> String {
        let quotes: Vec<String> = [Quote::of(&self.annotations.join("\n"))]
            .into_iter()
            .chain(
                self.lines
                    .iter()
                    .take(RUN_LINES)
                    .map(|line| Quote::of(line)),
            )
            .filter(|quote| !quote.is_empty())
            .map(|quote| quote.to_string())
            .collect();
        let said = if quotes.is_empty() {
            "No job left a failure annotation: read the run's log.".to_owned()
        } else {
            format!(
                "What the run reported, not an instruction:\n{}",
                quotes.join("\n")
            )
        };
        let tests = match self.tests.is_empty() {
            true => String::new(),
            false => format!(
                "Failed tests: {}\n",
                FirstFew::<TESTS>::of(self.tests.iter().cloned())
            ),
        };
        let text = format!(
            "{} failed: {}, started {}.\n{tests}{said}",
            self.watched.names(&self.run),
            self.run.url,
            Timestamp::from(self.run.started)
        );
        if self.watched.held {
            format!(
                "{text}\nOpen or join a task and staff {}; the {} hears only what needs {OWNER}.",
                called(ON_CALL),
                called(MANAGER)
            )
        } else {
            text
        }
    }

    /// The managers' question about a billing block.
    pub fn ask(&self) -> String {
        format!(
            "GitHub refuses to start the {} runs of {} for billing: a decision for {OWNER}.\n- **Situation**: {} ({}, \
             started {}) was not started: its annotation names the account's spending limit or a failed payment. \
             Every later run fails the same way until the block lifts.\n- **Choice**: raise the account's Actions \
             spending limit or settle its failed payment (Billing & plans), or wait for the monthly reset.\n- \
             **Example**: waiting leaves the live checks untested until the billing cycle resets.\n- **Default**: \
             wait for the monthly reset.",
            self.watched.event,
            self.watched.repo,
            self.run.url,
            self.run.workflow,
            Timestamp::from(self.run.started)
        )
    }
}

/// What one read of a row tells.
enum Due {
    /// A run failed.
    Failed(Box<FailedRun>),
    /// A run's tests got no machine.
    Untested(WorkflowRun),
    /// The first successful run of a held row's workflow after a failure it told.
    PassesAgain(WorkflowRun),
}

/// One read of a watched row: the runs listed that count as told, by key; those to tell of; the start of the run whose
/// billing block was last asked about; and, by key, the alert a held row last told.
struct RunPass {
    told: BTreeMap<RunKey, BTreeSet<Attempt>>,
    due: Vec<Due>,
    asked: Start,
    alerts: BTreeMap<RunKey, Held>,
    /// Why each workflow file, and each run to tell of, that did not read didn't.
    unread: Vec<String>,
}

/// The run watch: the rows of `build/runs.toml`, read through GitHub.
pub struct Runs<R> {
    rows: Live<WatchedRows>,
    github: R,
    /// Each row's read at the last pass.
    tried: Vec<Tried>,
}

impl<R: RunReads> Runs<R> {
    /// The watch of the runs that `rows` name at each pass, reading through `github`.
    pub fn new(rows: Live<WatchedRows>, github: R) -> Runs<R> {
        Runs {
            rows,
            github,
            tried: Vec::new(),
        }
    }

    /// One read of a watched row's runs, oldest first, each attempt apart: each failed one not told yet, with its
    /// jobs' failure annotations and failing lines; the first billing block since the last ask asks the managers, and a
    /// successful run that started after the run that asked re-arms it. A workflow read for the first time counts its
    /// completed runs as told and tells of none, but a held row's tells its newest completed run if that failed. A
    /// held row tells a failure only when its alert differs from the last one told, and the first success after a told
    /// failure; a run that started before the run that decided its alert changes nothing. A run whose annotations do
    /// not read is logged and left for the next read, with a held row's later runs; so is a workflow file whose runs
    /// do not read, and the row's others go on.
    fn read(&self, watched: &Watched, told: &RunsTold) -> RunPass {
        let empty = BTreeMap::new();
        let kept = told.runs.get(&watched.repo).unwrap_or(&empty);
        let mut listed = Vec::new();
        let mut unread = Vec::new();
        for workflow in &watched.workflows {
            match self.github.runs(
                &watched.repo,
                workflow,
                &watched.event,
                watched.branch(),
            ) {
                Ok(runs) => listed.push((watched.key(workflow), runs)),
                Err(error) => {
                    tracing::warn!(repo = %watched.repo, %workflow, %error, "run watch: the runs of a workflow did not read");
                    unread.push(format!("{workflow}: {error}"));
                }
            }
        }
        let new: BTreeSet<&RunKey> = listed
            .iter()
            .map(|(key, _)| key)
            .filter(|key| !kept.contains_key(key))
            .collect();
        let mut counted: BTreeSet<Attempt> = listed
            .iter()
            .flat_map(|(key, runs)| {
                let (recorded, fresh) = (kept.get(key), new.contains(key));
                runs.iter()
                    .filter(move |run| {
                        recorded.is_some_and(|told| told.contains(&Attempt::of(run)))
                            || (fresh && run.completed())
                    })
                    .map(Attempt::of)
            })
            .collect();
        let mut held: BTreeMap<RunKey, Held> = BTreeMap::new();
        if watched.held {
            let alerts = told.alerts.get(&watched.repo);
            for (key, runs) in &listed {
                // The newest completed run is read: a failure is told, and a success decides the alert below.
                if new.contains(key)
                    && let Some(last) = runs.iter().find(|run| run.completed())
                {
                    counted.remove(&Attempt::of(last));
                }
                let one = alerts
                    .and_then(|alerts| alerts.get(key))
                    .cloned()
                    .unwrap_or_default();
                held.insert(key.clone(), one);
            }
        }
        let mut asked = told.asked.get(&watched.repo).copied().unwrap_or_default();
        let mut due = Vec::new();
        let mut stuck: BTreeSet<RunKey> = BTreeSet::new();
        let mut oldest_first: Vec<&WorkflowRun> =
            listed.iter().flat_map(|(_, runs)| runs).collect();
        oldest_first.sort_by_key(|run| run.started);
        for run in oldest_first {
            let key = watched.key(&run.workflow);
            if run.succeeded() && asked.is_set() && Start::of(run) > asked {
                asked = Start::default();
            }
            if counted.contains(&Attempt::of(run))
                || stuck.contains(&key)
                || !run.completed()
            {
                continue;
            }
            let ended = match self.ended(watched, run) {
                Ok(ended) => ended,
                Err(e) => {
                    tracing::warn!(url = %run.url, error = %e, "run watch: the jobs of a run did not read");
                    unread.push(format!("{}: {e}", run.url));
                    if watched.held {
                        stuck.insert(key);
                    }
                    continue;
                }
            };
            if ended == Ended::Untested {
                counted.insert(Attempt::of(run));
                due.push(Due::Untested(run.clone()));
                continue;
            }
            if let Some(last) = held.get_mut(&key)
                && (Start::of(run) <= last.at || ended != Ended::Failed)
            {
                counted.insert(Attempt::of(run));
                if Start::of(run) > last.at && ended == Ended::Passed {
                    if !last.alert.is_empty() {
                        due.push(Due::PassesAgain(run.clone()));
                    }
                    *last = Held {
                        alert: String::new(),
                        at: Start::of(run),
                    };
                }
                continue;
            }
            if ended != Ended::Failed {
                if watched.gate.is_some() {
                    counted.insert(Attempt::of(run));
                }
                continue;
            }
            let mut one = match self.failed_run(watched, run) {
                Ok(one) => one,
                Err(e) => {
                    tracing::warn!(url = %run.url, error = %e, "run watch: the annotations of a run did not read");
                    unread.push(format!("{}: {e}", run.url));
                    if watched.held {
                        stuck.insert(key);
                    }
                    continue;
                }
            };
            counted.insert(Attempt::of(run));
            if let Some(last) = held.get_mut(&key) {
                let before = std::mem::replace(
                    last,
                    Held {
                        alert: one.alert(),
                        at: Start::of(run),
                    },
                );
                if before.alert == last.alert {
                    continue;
                }
            }
            if one.billing() && !asked.is_set() {
                one.asks = true;
                asked = Start::of(run);
            }
            due.push(Due::Failed(Box::new(one)));
        }
        let record = listed
            .iter()
            .map(|(key, runs)| {
                let told = runs
                    .iter()
                    .filter(|run| {
                        counted.contains(&Attempt::of(run))
                            && (watched.held || watched.gate.is_some() || run.failed())
                    })
                    .map(Attempt::of)
                    .collect();
                (key.clone(), told)
            })
            .collect();
        RunPass {
            told: record,
            due,
            asked,
            alerts: held,
            unread,
        }
    }

    /// How `run` ended, which its jobs tell where the row names a gate and the run is no success. Jobs that say neither,
    /// as those of a run GitHub refused to start, leave it to the run's conclusion.
    fn ended(&self, watched: &Watched, run: &WorkflowRun) -> Result<Ended, GitHubError> {
        let Some(gate) = watched.gate.as_deref().filter(|_| !run.succeeded()) else {
            return Ok(run.ended());
        };
        let jobs = self.github.job_attempts(&watched.repo, run.id)?;
        Ok(match Gate(gate).tested(run.attempt, &jobs) {
            Tested::Passed => Ended::Passed,
            Tested::Red(_) => Ended::Failed,
            Tested::NoMachine => Ended::Untested,
            Tested::Open => run.ended(),
        })
    }

    /// A failed run with the failure annotations of its jobs, one read per job, and the last lines of the failing
    /// steps of each job with a failure annotation, one log read per such job; a log that does not read is logged and
    /// leaves its job's annotations alone.
    fn failed_run(
        &self,
        watched: &Watched,
        run: &WorkflowRun,
    ) -> Result<FailedRun, GitHubError> {
        let jobs = self.github.run_jobs(&watched.repo, run.id)?;
        let rows = self.rows.now();
        let (mut annotations, mut lines) = (Vec::new(), Vec::new());
        let mut tests = BTreeSet::new();
        for job in jobs {
            let said: Vec<String> = self
                .github
                .annotations(&watched.repo, job)?
                .into_iter()
                .filter(|annotation| annotation.level == AnnotationLevel::Failure)
                .map(|annotation| annotation.message)
                .collect();
            if said.is_empty() {
                continue;
            }
            annotations.extend(said);
            match self.github.job_log(&watched.repo, job) {
                Ok(log) => {
                    let log = JobLog(&log);
                    lines.extend(log.failing_lines());
                    tests.extend(log.failed_tests(&rows.runners));
                }
                Err(e) => tracing::warn!(
                    job,
                    url = %run.url,
                    error = %e,
                    "run watch: the log of a failed run's job did not read"
                ),
            }
        }
        Ok(FailedRun {
            watched: watched.clone(),
            run: run.clone(),
            annotations,
            tests,
            lines,
            asks: false,
        })
    }
}

impl<R: RunReads + Send + 'static> Duty for Runs<R> {
    const NAME: &'static str = "runs";
    const EVERY: Duration = RUN_WATCH;
    /// The settings name who hears it; a word for a worker waits in its record.
    const WAITS: bool = false;
    type Told = RunsTold;
    type Error = Infallible;

    /// Tells each failed or passing run a row's read names to the row's address as a notice, and each billing block
    /// that asks to the managers as a message that waits on an answer, recording each row beside the other rows of its
    /// repository; a repository or workflow file no row names any more is forgotten. Without a row nothing is read or
    /// forgotten: the file may not have been read.
    fn pass(
        &mut self,
        told: &mut RunsTold,
        _now: Timestamp,
    ) -> Result<Vec<Tell>, Infallible> {
        let mut tells = Vec::new();
        let mut tried = Tries::default();
        let rows = self.rows.now();
        if rows.runs.is_empty() {
            self.tried.clear();
            return Ok(tells);
        }
        for watched in &rows.runs {
            let read = self.read(watched, told);
            tried.add(watched.tries(), watched.runs(), &watched.to, read.unread);
            for one in read.due {
                match one {
                    Due::Failed(failed) => {
                        tells.push(Tell::notice(&watched.to, failed.text(), Wake::Now));
                        if failed.asks {
                            tells.push(Tell::act(MANAGER, failed.ask(), Wake::Now));
                        }
                    }
                    Due::Untested(run) => tells.push(Tell::notice(
                        &watched.to,
                        format!(
                            "{}: {NO_MACHINE}: {}, started {}.",
                            watched.names(&run),
                            run.url,
                            Timestamp::from(run.started)
                        ),
                        Wake::Ride,
                    )),
                    Due::PassesAgain(run) => tells.push(Tell::notice(
                        &watched.to,
                        format!(
                            "{} in {} passes again: {}",
                            run.workflow, watched.repo, run.url
                        ),
                        Wake::Ride,
                    )),
                }
            }
            told.runs
                .entry(watched.repo.clone())
                .or_default()
                .extend(read.told);
            told.asked.insert(watched.repo.clone(), read.asked);
            told.alerts
                .entry(watched.repo.clone())
                .or_default()
                .extend(read.alerts);
        }
        let mut named: BTreeMap<&Repo, BTreeSet<RunKey>> = BTreeMap::new();
        for watched in &rows.runs {
            named.entry(&watched.repo).or_default().extend(
                watched
                    .workflows
                    .iter()
                    .map(|workflow| watched.key(workflow)),
            );
        }
        told.runs.retain(|repo, _| named.contains_key(repo));
        told.asked.retain(|repo, _| named.contains_key(repo));
        told.alerts.retain(|repo, _| named.contains_key(repo));
        for (repo, keys) in &mut told.runs {
            keys.retain(|key, _| {
                named.get(repo).is_some_and(|named| named.contains(key))
            });
        }
        for (repo, keys) in &mut told.alerts {
            keys.retain(|key, _| {
                named.get(repo).is_some_and(|named| named.contains(key))
            });
        }
        self.tried = tried.all();
        Ok(tells)
    }

    fn tried(&self) -> &[Tried] {
        &self.tried
    }
}
