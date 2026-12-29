//! The tests of `co` that run on this Mac: those that start a fence, for the newest commit of main, since macOS starts no
//! fence inside another and so no session runs them; and the whole suite, once for each numbered version. A program of its
//! own runs them. A duty starts it once the checks of a commit ended, another at a quiet hour of the day.
//! A team lead hears when the tests that fail, or that this Mac has no program for, are others than before. Nothing waits for
//! them.

use std::{
    collections::BTreeSet,
    fs,
    io,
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
use co_messages::messages::record::Wake;
use jiff::{
    SignedDuration,
    Timestamp,
    civil::Time,
    tz::TimeZone,
};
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
/// The branch whose commits are tested.
const MAIN: &str = "main";
/// How long after its hour the whole suite may still start: a pass comes in each hour.
const LATE: SignedDuration = SignedDuration::from_hours(2);
/// As many calls in a row that ran no tests are told.
const TOLD_AT: u32 = 2;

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
    /// Nothing is known of them; a later call may run them.
    NotRun {
        /// The commit; none where the call found none.
        commit: Option<Sha>,
        /// Why.
        why: String,
    },
}

/// The last call's end, which the program writes and its duty reads.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LastCall {
    /// When it ended.
    pub at: Timestamp,
    /// How far it came.
    pub end: End,
}

impl LastCall {
    /// The one in `file`; none before the first call ended.
    pub fn read(file: &Path) -> io::Result<Option<LastCall>> {
        let Some(text) = fs::read(file).if_there()?.filter(|text| !text.is_empty())
        else {
            return Ok(None);
        };
        Ok(Some(serde_json::from_slice(&text)?))
    }

    /// Where the program writes what the tests said, for a call that writes to `file`.
    pub fn said(file: &Path) -> PathBuf {
        file.with_extension("txt")
    }

    /// Writes it to `file`.
    pub fn keep(&self, file: &Path) -> io::Result<()> {
        file.replace_with(&serde_json::to_vec(self)?)
    }
}

/// What a duty has done, by whoever can.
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
            && event.branch.as_deref() == Some(MAIN)
            && event
                .workflow
                .as_ref()
                .is_none_or(|file| *file == self.checks)
        {
            self.bell.ring();
        }
    }
}

/// Which tests a duty has run, and when.
pub trait Tests: Send + 'static {
    /// The duty's name.
    const NAME: &'static str;
    /// What the tests are, after `The tests`.
    const WHICH: &'static str;
    /// When they are tried again where they did not run.
    const AGAIN: &'static str;

    /// What came that may let them run.
    fn news(&self) -> Option<Box<dyn News>> {
        None
    }

    /// Whether the program starts at `now`: it did last at `started`, and `ended` says that the last call's end is no new one
    /// that ran no tests.
    fn due(&self, now: Timestamp, started: Option<Timestamp>, ended: bool) -> bool;
}

/// Those that start a fence: for each commit, once its checks ended.
pub struct Fenced(pub BellNews);

impl Tests for Fenced {
    const NAME: &'static str = "fence-tests";
    const WHICH: &'static str = "that start a fence";
    const AGAIN: &'static str = "Each commit's checks have them tried again.";

    fn news(&self) -> Option<Box<dyn News>> {
        self.0.taken()
    }

    // A call that ran no tests is followed by one at the next news or hour, never at once.
    fn due(&self, _now: Timestamp, started: Option<Timestamp>, ended: bool) -> bool {
        started.is_none() || ended
    }
}

/// All of a numbered version, once a day from this time on, in UTC. The program finds none to test where they ran before.
pub struct Whole(pub Time);

impl Tests for Whole {
    const NAME: &'static str = "whole-suite";
    const WHICH: &'static str = "of a numbered version";
    const AGAIN: &'static str = "They are tried again the next day.";

    fn due(&self, now: Timestamp, started: Option<Timestamp>, _ended: bool) -> bool {
        let day = now.to_zoned(TimeZone::UTC).date();
        // A window that begins late in the evening ends on the day after.
        let begun = [Some(day), day.yesterday().ok()]
            .into_iter()
            .flatten()
            .filter_map(|day| day.to_datetime(self.0).to_zoned(TimeZone::UTC).ok())
            .map(|from| from.timestamp())
            .find(|from| *from <= now);
        begun.is_some_and(|from| {
            now.duration_since(from) < LATE && started.is_none_or(|last| last < from)
        })
    }
}

/// Why a pass did not end: the last call's end did not read, or the program did not start.
#[derive(Debug, Error)]
#[error("{}: {error}", file.display())]
pub struct SuiteTestsError {
    file: PathBuf,
    error: io::Error,
}

/// What a duty keeps between passes.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SuiteTestsTold {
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

impl SuiteTestsTold {
    /// Takes `end` in, and gives what a lead hears of it: other tests that fail or were left out, or that none run. What they
    /// said stands in `said`.
    fn takes<T: Tests>(&mut self, end: End, said: &Path) -> Option<Tell> {
        let which = T::WHICH;
        let (commit, red, left) = match end {
            End::Ran { commit, red, left } => (commit, red, left),
            End::NotRun { why, .. } => {
                self.missed = self.missed.saturating_add(1);
                return (self.missed == TOLD_AT).then(|| {
                    let told = format!(
                        "**The tests {which} do not run on this Mac:** {TOLD_AT} calls in a row ended before them. \
                         {}\n{why}",
                        T::AGAIN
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
            let told =
                format!("The tests {which} all pass again on this Mac, at {commit}.");
            return Some(Tell::notice(TEAM_LEAD, told, Wake::Ride));
        }
        let told: String = [
            ("fail on this Mac", &self.red),
            (
                "did not run, as this Mac has no program for them",
                &self.left,
            ),
        ]
        .into_iter()
        .filter(|(_, tests)| !tests.is_empty())
        .map(|(what, tests)| {
            let tests: String =
                tests.iter().map(|test| format!("\n- `{test}`")).collect();
            format!("**Tests {which} {what}, at {commit}:**{tests}\n\n")
        })
        .collect();
        let told = format!(
            "{told}{before} Nothing waits for them. What they said: {}",
            said.display()
        );
        Some(Tell::act(TEAM_LEAD, told, Wake::Now))
    }
}

/// The duty over the tests `T`.
pub struct SuiteTests<T, R> {
    /// Which, and when they are due.
    tests: T,
    /// Who starts the program.
    runs: R,
    /// Where the program writes its end.
    last_call: PathBuf,
    /// When this daemon started it last.
    started: Option<Timestamp>,
}

impl<T: Tests, R: RunsTests> SuiteTests<T, R> {
    /// The duty over the calls that write to `last_call`. It lays that file where no call ended yet: the duty hears of a file
    /// alone that is there as it starts.
    pub fn of(tests: T, runs: R, last_call: PathBuf) -> io::Result<SuiteTests<T, R>> {
        if !last_call.try_exists()? {
            if let Some(folder) = last_call.parent() {
                fs::create_dir_all(folder)?;
            }
            last_call.replace_with(b"")?;
        }
        Ok(SuiteTests {
            tests,
            runs,
            last_call,
            started: None,
        })
    }

    fn failed(&self, error: io::Error) -> SuiteTestsError {
        SuiteTestsError {
            file: self.last_call.clone(),
            error,
        }
    }
}

impl<T: Tests, R: RunsTests> Duty for SuiteTests<T, R> {
    const NAME: &'static str = T::NAME;
    const EVERY: Duration = PACE;
    type Told = SuiteTestsTold;
    type Error = SuiteTestsError;

    fn follows(&self) -> Vec<PathBuf> {
        vec![self.last_call.clone()]
    }

    fn news(&self) -> io::Result<Option<Box<dyn News>>> {
        Ok(self.tests.news())
    }

    fn pass(
        &mut self,
        told: &mut SuiteTestsTold,
        now: Timestamp,
    ) -> Result<Vec<Tell>, SuiteTestsError> {
        let last = LastCall::read(&self.last_call).map_err(|e| self.failed(e))?;
        let new = last.filter(|last| told.read != Some(last.at));
        let ended = !matches!(
            &new,
            Some(LastCall {
                end: End::NotRun { .. },
                ..
            })
        );
        told.read = new.as_ref().map(|last| last.at).or(told.read);
        let said = LastCall::said(&self.last_call);
        let tell = new.and_then(|last| told.takes::<T>(last.end, &said));
        if self.tests.due(now, self.started, ended) {
            self.runs.start().map_err(|e| self.failed(e))?;
            self.started = Some(now);
        }
        Ok(tell.into_iter().collect())
    }
}
