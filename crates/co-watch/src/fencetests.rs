//! The tests that macOS alone runs, on this Mac for the newest commit of `co`'s main: those that start a fence, which starts
//! inside no other, so no session runs them, and those that no other system compiles. A program of its own runs them, and
//! this duty starts it once the checks of a commit ended. A team lead hears when the tests that fail, or that this Mac has no
//! program for, are others than before. Nothing waits for them.

use std::{
    collections::BTreeSet,
    fs,
    io,
    mem,
    path::{
        Path,
        PathBuf,
    },
    time::Duration,
};

use co_core::{
    IfThere as _,
    Replace as _,
    Repo,
    Sha,
    TEAM_LEAD,
};
use co_github::Commit;
use co_messages::messages::record::Wake;
use jiff::Timestamp;
use serde::{
    Deserialize,
    Serialize,
};
use thiserror::Error;

use crate::{
    duty::{
        Duty,
        News,
        Tell,
        news::{
            Bell,
            BellNews,
        },
    },
    event::GitHubEvent,
    hook::Kind,
    prs::Hears,
};

/// How often the duty looks with no news, for an event that never came.
const PACE: Duration = Duration::from_secs(60 * 60);
/// As many calls in a row that ran no tests are told.
const TOLD_AT: u32 = 2;
/// How long after a call that gave way the next one starts.
const AGAIN: Duration = Duration::from_secs(10 * 60);
/// Tests that gave way for as long are told.
const WAITED: Duration = Duration::from_secs(3 * 60 * 60);

/// How far a call of the program came.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub enum End {
    /// The tests ran.
    Ran {
        /// The commit that they are of.
        commit: Sha,
        /// Those that failed.
        red: BTreeSet<String>,
        /// Those that this machine has no program for.
        left: BTreeSet<String>,
    },
    /// The build of a version went first; a later call runs them.
    GaveWay {
        /// When the first of the calls in a row that gave way ended.
        since: Timestamp,
    },
    /// Nothing is known of them; a later call may run them.
    NotRun {
        /// The commit; none where the call found none.
        commit: Option<Sha>,
        /// Why.
        why: String,
    },
}

/// The last call's end, which the program writes and the duty reads.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LastCall {
    /// When it ended.
    pub at: Timestamp,
    /// How far it came.
    pub end: End,
}

/// Since when the tests give way, as the call that ended `at` left it beside its end. A version that does not know
/// [`End::GaveWay`] reads that end as [`End::NotRun`], and nothing of this.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Waits {
    at: Timestamp,
    since: Timestamp,
}

impl Waits {
    /// Where it stands beside the end in `file`.
    fn beside(file: &Path) -> PathBuf {
        file.with_extension("waits.json")
    }

    /// The one beside `file`; none where no call gave way yet.
    fn read(file: &Path) -> io::Result<Option<Waits>> {
        let text = fs::read(Waits::beside(file)).if_there()?;
        Ok(text.map(|text| serde_json::from_slice(&text)).transpose()?)
    }
}

impl LastCall {
    /// The one in `file`; none before the first call ended.
    pub fn read(file: &Path) -> io::Result<Option<LastCall>> {
        let Some(text) = fs::read(file).if_there()?.filter(|text| !text.is_empty())
        else {
            return Ok(None);
        };
        let mut last: LastCall = serde_json::from_slice(&text)?;
        if matches!(last.end, End::NotRun { .. })
            && let Some(waits) = Waits::read(file)?
            && waits.at == last.at
        {
            last.end = End::GaveWay { since: waits.since };
        }
        Ok(Some(last))
    }

    /// Where the program writes what the tests said, for a call that writes to `file`.
    pub fn said(file: &Path) -> PathBuf {
        file.with_extension("txt")
    }

    /// Writes it to `file`, and before it what [`Waits`] holds of tests that gave way.
    pub fn keep(&self, file: &Path) -> io::Result<()> {
        let End::GaveWay { since } = self.end else {
            return file.replace_with(&serde_json::to_vec(self)?);
        };
        let waits = Waits { at: self.at, since };
        Waits::beside(file).replace_with(&serde_json::to_vec(&waits)?)?;
        let end = End::NotRun {
            commit: None,
            why: "the build of a version went first".to_owned(),
        };
        file.replace_with(&serde_json::to_vec(&LastCall { at: self.at, end })?)
    }
}

/// That somebody asked for the tests, also at a commit that they ran at before. Who asks writes it, and the program writes
/// beside it which one it met last: one that comes while the tests run stands until a later call.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Asked {
    /// When.
    pub at: Timestamp,
}

impl Asked {
    /// Where it stands beside the end in `file`.
    fn beside(file: &Path) -> PathBuf {
        file.with_extension("asked.json")
    }

    /// Where the one that was met last stands.
    fn met(file: &Path) -> PathBuf {
        file.with_extension("met.json")
    }

    fn read(file: &Path) -> io::Result<Option<Asked>> {
        let text = fs::read(file).if_there()?.filter(|text| !text.is_empty());
        Ok(text.map(|text| serde_json::from_slice(&text)).transpose()?)
    }

    /// The one beside `file` that no call met yet.
    pub fn open(file: &Path) -> io::Result<Option<Asked>> {
        let met = Asked::read(&Asked::met(file))?;
        Ok(
            Asked::read(&Asked::beside(file))?
                .filter(|asked| met.as_ref() != Some(asked)),
        )
    }

    /// Writes it beside `file`, which the duty hears.
    pub fn keep(&self, file: &Path) -> io::Result<()> {
        Asked::beside(file).replace_with(&serde_json::to_vec(self)?)
    }

    /// Writes beside `file` that the tests ran for it.
    pub fn meet(&self, file: &Path) -> io::Result<()> {
        Asked::met(file).replace_with(&serde_json::to_vec(self)?)
    }
}

/// What the duty has done, by whoever can.
pub trait RunsTests: Send + 'static {
    /// Starts the program, which outlives the daemon. One that runs already goes on, and the new one ends at once, as does
    /// one that finds nothing to test.
    fn start(&self) -> io::Result<()>;
}

/// Hears that the checks of a commit on the main branch of `co` ended.
pub struct ChecksNews {
    program: Repo,
    checks: String,
    bell: Bell,
}

impl ChecksNews {
    /// What hears of `program`, whose workflow file `checks` proves a commit, and what the duty waits on.
    pub fn of(program: Repo, checks: &str) -> (ChecksNews, BellNews) {
        let (bell, rung) = Bell::hung();
        let news = ChecksNews {
            program,
            checks: checks.to_owned(),
            bell,
        };
        (news, rung)
    }
}

impl Hears for ChecksNews {
    fn hear(&self, event: &GitHubEvent) {
        if event.kind == Kind::WorkflowRun
            && event.repo == self.program
            && !event.going
            && event.branch.as_deref() == Some(Commit::MAIN)
            && event
                .workflow
                .as_ref()
                .is_none_or(|file| *file == self.checks)
        {
            self.bell.ring();
        }
    }
}

/// Why a pass did not end: the last call's end did not read, or the program did not start.
#[derive(Debug, Error)]
#[error("{}: {error}", file.display())]
pub struct FenceTestsError {
    file: PathBuf,
    error: io::Error,
}

/// What the duty keeps between passes.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FenceTestsTold {
    /// The end of the call that was read last.
    read: Option<Timestamp>,
    /// The tests that failed as a lead heard last.
    red: BTreeSet<String>,
    /// Those without a program here, as a lead heard last.
    left: BTreeSet<String>,
    /// The last commit whose tests all ran and passed.
    passed: Option<Sha>,
    /// How many calls in a row ran no tests.
    missed: u32,
}

impl FenceTestsTold {
    /// Takes in how the call `last` ended, and gives what a lead hears of it: other tests that fail or were left out, or that
    /// none run. What they said stands in `said`.
    fn takes(&mut self, last: LastCall, said: &Path) -> Option<Tell> {
        let before = self.read.replace(last.at);
        let (commit, red, left) = match last.end {
            End::Ran { commit, red, left } => (commit, red, left),
            End::GaveWay { since } => {
                let is_long = |at: Timestamp| {
                    Duration::try_from(at.duration_since(since))
                        .is_ok_and(|waited| waited >= WAITED)
                };
                return (is_long(last.at) && !before.is_some_and(is_long)).then(|| {
                    let told = format!(
                        "**The tests for macOS alone have not run on this Mac since {since}:** the build of a version \
                         went first at each call. They are tried again every {} minutes; `co run list` shows the \
                         builds.",
                        AGAIN.as_secs() / 60
                    );
                    Tell::act(TEAM_LEAD, told, Wake::Now)
                });
            }
            End::NotRun { why, .. } => {
                self.missed = self.missed.saturating_add(1);
                return (self.missed == TOLD_AT).then(|| {
                    let told = format!(
                        "**The tests for macOS alone do not run on this Mac:** {TOLD_AT} calls in a row ended before \
                         them. Each commit's checks have them tried again.\n{why}"
                    );
                    Tell::act(TEAM_LEAD, told, Wake::Now)
                });
            }
        };
        self.missed = 0;
        let before = self.passed.as_ref().map_or_else(
            || "No commit before it passed them all here.".to_owned(),
            |passed| format!("The last commit that passed them all: {passed}."),
        );
        let passes = red.is_empty() && left.is_empty();
        if passes {
            self.passed = Some(commit.clone());
        }
        if red == self.red && left == self.left {
            return None;
        }
        (self.red, self.left) = (red, left);
        if passes {
            let told = format!(
                "The tests for macOS alone all pass again on this Mac, at {commit}."
            );
            return Some(Tell::notice(TEAM_LEAD, told, Wake::Ride));
        }
        let told: String = [
            ("Tests for macOS alone fail on this Mac", &self.red),
            (
                "Tests for macOS alone did not run, as this Mac has no program for them",
                &self.left,
            ),
        ]
        .into_iter()
        .filter(|(_, tests)| !tests.is_empty())
        .map(|(what, tests)| {
            let tests: String =
                tests.iter().map(|test| format!("\n- `{test}`")).collect();
            format!("**{what}, at {commit}:**{tests}\n\n")
        })
        .collect();
        let told = format!(
            "{told}{before} Nothing waits for them. What they said: {}",
            said.display()
        );
        Some(Tell::act(TEAM_LEAD, told, Wake::Now))
    }
}

/// The duty.
pub struct FenceTests<R> {
    /// Who starts the program.
    runs: R,
    /// Where the program writes its end.
    last_call: PathBuf,
    /// What rings when a commit may be proven.
    rung: BellNews,
    /// Whether this daemon started it yet.
    started: bool,
    /// When it starts one after a call that gave way.
    again: Option<Timestamp>,
}

impl<R: RunsTests> FenceTests<R> {
    /// The duty over the calls that write to `last_call`. It lays that file where no call ended yet, and the one of who asks:
    /// the duty hears of a file alone that is there as it starts.
    pub fn of(runs: R, last_call: PathBuf, rung: BellNews) -> io::Result<FenceTests<R>> {
        if let Some(folder) = last_call.parent() {
            fs::create_dir_all(folder)?;
        }
        for file in [&last_call, &Asked::beside(&last_call)] {
            if !file.try_exists()? {
                file.replace_with(b"")?;
            }
        }
        Ok(FenceTests {
            runs,
            last_call,
            rung,
            started: false,
            again: None,
        })
    }

    fn failed(&self, error: io::Error) -> FenceTestsError {
        FenceTestsError {
            file: self.last_call.clone(),
            error,
        }
    }
}

impl<R: RunsTests> Duty for FenceTests<R> {
    const NAME: &'static str = "fence-tests";
    const EVERY: Duration = PACE;
    /// Its words go to leads and managers alone.
    const WAITS: bool = false;
    type Told = FenceTestsTold;
    type Error = FenceTestsError;

    fn follows(&self) -> Vec<PathBuf> {
        vec![self.last_call.clone(), Asked::beside(&self.last_call)]
    }

    fn news(&self) -> io::Result<Option<Box<dyn News>>> {
        Ok(self.rung.taken())
    }

    fn next(&self, _now: Timestamp) -> Option<Timestamp> {
        self.again
    }

    fn pass(
        &mut self,
        told: &mut FenceTestsTold,
        now: Timestamp,
    ) -> Result<Vec<Tell>, FenceTestsError> {
        let last = LastCall::read(&self.last_call).map_err(|e| self.failed(e))?;
        let new = last.filter(|last| told.read != Some(last.at));
        let first = !mem::replace(&mut self.started, true);
        // A call that ran no tests is followed by one at the next news or hour, never at once; one that gave way, sooner.
        let (again, later) = match new.as_ref().map(|last| &last.end) {
            Some(End::NotRun { .. }) => (false, None),
            Some(End::GaveWay { .. }) => (false, now.checked_add(AGAIN).ok()),
            Some(End::Ran { .. }) | None => (true, None),
        };
        let said = LastCall::said(&self.last_call);
        let tell = new.and_then(|last| told.takes(last, &said));
        let starts = first || again;
        self.again = later.filter(|_| !starts);
        if starts {
            self.runs.start().map_err(|e| self.failed(e))?;
        }
        Ok(tell.into_iter().collect())
    }
}
