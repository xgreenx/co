//! The versions of `co` that follow each other: a program of its own brings the next one, for an install starts the
//! daemon anew, and this duty starts it again whenever something moved that it may wait for. What it opened goes to the
//! reviewers, and what stopped it is told to a team lead once.

use std::fs;
use std::io;
use std::mem;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use co_core::{IfThere as _, PullRequestRef, Refusal, Replace as _, Repo, Sha, TEAM_LEAD, Whole as _};
use co_messages::messages::record::Wake;
use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::duty::{Duty, News, Tell};
use crate::event::GitHubEvent;
use crate::hook::Kind;
use crate::prs::Hears;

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
    /// It opened this request.
    Opened(Opened),
    /// It opened the request of a number, beside the way.
    Numbered(Opened),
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
    /// The same for `opened`, the request of a number.
    fn number(&self, opened: &Opened) -> Result<(), Refusal>;
}

/// Hears what may let the program go on: the end of the workflow that releases `co`, and a push to the main branch of the
/// company's repository, which may name another version.
pub struct TrainNews {
    program: Repo,
    releases: String,
    company: Repo,
    bell: SyncSender<()>,
}

/// The bell that [`TrainNews`] rings; the first who waits on it takes it.
#[derive(Clone)]
pub struct TrainBell(Arc<Mutex<Option<Receiver<()>>>>);

impl TrainNews {
    /// What hears of `program`, whose workflow file `releases` builds a version, and of `company`, and what the duty
    /// waits on.
    pub fn of(program: Repo, releases: &str, company: Repo) -> (TrainNews, TrainBell) {
        // One place: news that waits already covers the next.
        let (bell, rung) = mpsc::sync_channel(1);
        let news = TrainNews {
            program,
            releases: releases.to_owned(),
            company,
            bell,
        };
        (news, TrainBell(Arc::new(Mutex::new(Some(rung)))))
    }
}

impl Hears for TrainNews {
    fn hear(&self, event: &GitHubEvent) {
        let ours = match event.kind {
            Kind::WorkflowRun => {
                event.repo == self.program
                    && !event.going
                    && event.workflow.as_ref().is_none_or(|file| *file == self.releases)
            }
            Kind::Push => event.repo == self.company && event.branch.as_deref() == Some(MAIN),
            _ => false,
        };
        if ours {
            // Full or closed: a look is due already, or nobody looks.
            let _ = self.bell.try_send(());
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
    bell: TrainBell,
    /// Whether this daemon started it yet.
    started: bool,
}

impl<D: Drives> Train<D> {
    /// The duty over the calls that write to `last_call`, which it lays where no call has ended yet: the duty hears of
    /// a file alone that is there as it starts.
    pub fn of(drives: D, last_call: PathBuf, bell: TrainBell) -> io::Result<Train<D>> {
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
            bell,
            started: false,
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

    /// The first call takes the bell.
    fn news(&self) -> io::Result<Option<Box<dyn News>>> {
        let bell = self.bell.0.lock().whole().take();
        Ok(bell.map(|bell| Box::new(bell) as Box<dyn News>))
    }

    fn pass(&mut self, told: &mut TrainTold, _now: Timestamp) -> Result<Vec<Tell>, TrainError> {
        let last = fs::read(&self.last_call).if_there().map_err(|e| self.failed(e))?;
        let last: Option<LastCall> = last
            .map(|last| serde_json::from_slice(&last))
            .transpose()
            .map_err(|e| self.failed(e.into()))?;
        let new = last.filter(|last| told.read != Some(last.at));
        let first = !mem::replace(&mut self.started, true);
        let mut tells = Vec::new();
        // Its own end brings a pass too, and only one that brought a version live, or cut a number before it looked for a
        // version, is a reason to begin again.
        let again = match &new {
            None => true,
            Some(LastCall { end, .. }) => {
                match end {
                    End::Opened(opened) => self.drives.offer(opened)?,
                    End::Numbered(opened) => self.drives.number(opened)?,
                    End::Missed(_) if !told.missed => {}
                    End::Stopped(why) | End::Missed(why) if told.told.as_ref() != Some(why) => {
                        tells.push(Tell::ask(
                            TEAM_LEAD,
                            format!("**`co version next` stopped.**\n{why}"),
                            Wake::Now,
                        ));
                        told.told = Some(why.clone());
                    }
                    End::Stopped(_) | End::Missed(_) | End::Waits => {}
                    End::Live | End::Newest => told.told = None,
                }
                told.missed = matches!(end, End::Missed(_));
                matches!(end, End::Live | End::Numbered(_))
            }
        };
        told.read = new.map(|last| last.at).or(told.read);
        if first || again {
            self.drives.start().map_err(|e| self.failed(e))?;
        }
        Ok(tells)
    }
}
