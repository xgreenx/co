//! The versions of `co` that follow each other: a program of its own brings the next one, for an install starts the
//! daemon anew, and this duty starts it again whenever something moved that it may wait for. What it opened goes to the
//! reviewers, and what stopped it is told to a team lead once.

use std::{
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
    PullRequestRef,
    Refusal,
    Replace as _,
    Repo,
    Sha,
    TEAM_LEAD,
};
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
/// The branch of the company's repository that names the version.
const MAIN: &str = "main";

/// A request that the program opened.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Opened {
    /// The request.
    pub pr: PullRequestRef,
    /// Its head.
    pub head: Sha,
    /// The commands of the company that its trial passed.
    pub passed: Vec<String>,
    /// The files that the version lays in the company's checkout and that this request brings beside the pin.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub laid: Vec<String>,
}

/// How far a call of the program came.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub enum End {
    /// A version passed its look; a newer one may be out by now.
    Live,
    /// Nothing newer is out.
    Newest,
    /// Nothing newer is out, and this machine may build a version from then on.
    Until(Timestamp),
    /// Somebody said what was done about what stopped the way, and it goes on with the next call.
    Answered,
    /// It opened this request.
    Opened(Opened),
    /// The open request waits to merge.
    Waits,
    /// It stopped, and says why.
    Stopped(String),
    /// It stopped at a step that a later call may pass, such as a question to GitHub, and says why.
    Missed(String),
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

impl LastCall {
    /// Writes it to `file`.
    pub fn keep(&self, file: &Path) -> io::Result<()> {
        file.replace_with(&serde_json::to_vec(self)?)
    }
}

/// What the duty has done, by whoever can.
pub trait Drives: Send + 'static {
    /// Starts the program, which outlives the daemon. One that runs already goes on, and the new one ends at once.
    fn start(&self) -> io::Result<()>;
    /// Links `opened` in the watcher's name, opens it to its reviewers, and asks for its merge; done before, nothing
    /// changes.
    fn offer(&self, opened: &Opened) -> Result<(), Refusal>;
    /// The look at the version that serves ended, well or not: the merge of the next one waited for it.
    fn looked(&self);
}

/// Hears what may let the program go on: the end of the workflow that releases `co`, that of its tests on its main branch,
/// after which a version may be built here, and a push to the main branch of the company's repository, which may name
/// another version.
pub struct TrainNews {
    program: Repo,
    releases: String,
    tests: String,
    company: Repo,
    bell: Bell,
}

impl TrainNews {
    /// What hears of `program`, whose workflow file `releases` builds a version and whose `tests` prove a commit, and of
    /// `company`, and what the duty waits on.
    pub fn of(
        program: Repo,
        (releases, tests): (&str, &str),
        company: Repo,
    ) -> (TrainNews, BellNews) {
        let (bell, rung) = Bell::hung();
        let news = TrainNews {
            program,
            releases: releases.to_owned(),
            tests: tests.to_owned(),
            company,
            bell,
        };
        (news, rung)
    }
}

impl Hears for TrainNews {
    fn hear(&self, event: &GitHubEvent) {
        let ours = match event.kind {
            Kind::WorkflowRun => {
                event.repo == self.program
                    && !event.going
                    && event.workflow.as_ref().is_none_or(|file| {
                        *file == self.releases
                            || *file == self.tests
                                && event.branch.as_deref() == Some(MAIN)
                    })
            }
            Kind::Push => {
                event.repo == self.company && event.branch.as_deref() == Some(MAIN)
            }
            _ => false,
        };
        if ours {
            self.bell.ring();
        }
    }
}

/// Why a pass did not end.
#[derive(Debug, Error)]
pub enum TrainError {
    /// The last call's end did not read, or the program did not start.
    #[error("{file}: {error}")]
    File {
        /// The file.
        file: String,
        /// Why.
        error: io::Error,
    },
    /// The request was not offered.
    #[error(transparent)]
    Offer(#[from] Refusal),
}

/// What the duty keeps between passes.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TrainTold {
    /// The end of the call that was read last.
    read: Option<Timestamp>,
    /// What a lead was told last; none once the way goes on.
    told: Option<String>,
    /// Whether that call missed a step: a lead hears of it once the next one misses one too.
    missed: bool,
}

/// The duty.
pub struct Train<D> {
    /// Who starts the program and offers its request.
    drives: D,
    /// Where the program writes its end.
    last_call: PathBuf,
    /// What rings when it may go on.
    rung: BellNews,
    /// Whether this daemon started it yet.
    started: bool,
    /// When it has something to do again, as its last call said; none once it started since.
    until: Option<Timestamp>,
}

impl<D: Drives> Train<D> {
    /// The duty over the calls that write to `last_call`, which it lays where no call has ended yet: the duty hears of
    /// a file alone that is there as it starts.
    pub fn of(drives: D, last_call: PathBuf, rung: BellNews) -> io::Result<Train<D>> {
        if !last_call.try_exists()? {
            if let Some(folder) = last_call.parent() {
                fs::create_dir_all(folder)?;
            }
            let none = LastCall {
                at: Timestamp::UNIX_EPOCH,
                end: End::Newest,
            };
            none.keep(&last_call)?;
        }
        Ok(Train {
            drives,
            last_call,
            rung,
            started: false,
            until: None,
        })
    }

    fn failed(&self, error: io::Error) -> TrainError {
        TrainError::File {
            file: self.last_call.display().to_string(),
            error,
        }
    }
}

impl<D: Drives> Duty for Train<D> {
    const NAME: &'static str = "train";
    const EVERY: Duration = PACE;
    type Told = TrainTold;
    type Error = TrainError;

    fn follows(&self) -> Vec<PathBuf> {
        vec![self.last_call.clone()]
    }

    fn news(&self) -> io::Result<Option<Box<dyn News>>> {
        Ok(self.rung.taken())
    }

    fn next(&self, _now: Timestamp) -> Option<Timestamp> {
        self.until
    }

    fn pass(
        &mut self,
        told: &mut TrainTold,
        _now: Timestamp,
    ) -> Result<Vec<Tell>, TrainError> {
        let last = fs::read(&self.last_call)
            .if_there()
            .map_err(|e| self.failed(e))?;
        let last: Option<LastCall> = last
            .map(|last| serde_json::from_slice(&last))
            .transpose()
            .map_err(|e| self.failed(e.into()))?;
        let new = last.filter(|last| told.read != Some(last.at));
        let first = !mem::replace(&mut self.started, true);
        let mut tells = Vec::new();
        // Its own end brings a pass too, and only one that brought a version live, or an answer to
        // what stopped it, is a reason to begin again.
        let again = match &new {
            None => true,
            Some(LastCall { end, .. }) => {
                match end {
                    End::Opened(opened) => self.drives.offer(opened)?,
                    End::Missed(_) if !told.missed => {}
                    End::Stopped(why) | End::Missed(why)
                        if told.told.as_ref() != Some(why) =>
                    {
                        tells.push(Tell::ask(
                            TEAM_LEAD,
                            format!("**`co version next` stopped.**\n{why}"),
                            Wake::Now,
                        ));
                        told.told = Some(why.clone());
                    }
                    End::Stopped(_) | End::Missed(_) | End::Waits => {}
                    End::Live | End::Newest | End::Until(_) | End::Answered => {
                        told.told = None
                    }
                }
                if matches!(end, End::Live | End::Stopped(_)) {
                    self.drives.looked();
                }
                told.missed = matches!(end, End::Missed(_));
                self.until = match end {
                    End::Until(at) => Some(*at),
                    _ => None,
                };
                matches!(end, End::Live | End::Answered)
            }
        };
        told.read = new.map(|last| last.at).or(told.read);
        if first || again {
            self.drives.start().map_err(|e| self.failed(e))?;
            self.until = None;
        }
        Ok(tells)
    }
}
