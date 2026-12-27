//! The end of a run whose tests GitHub's machines have. The daemon alone asks GitHub, and the process that waits for
//! the run reads what the daemon wrote: it needs no token, so it may be of another version than the daemon.

use std::{
    io,
    path::Path,
    sync::{
        Arc,
        mpsc,
    },
    time::Duration,
};

use co_core::{
    Build,
    ConfigError,
    Sha,
};
use co_github::{
    GitHub,
    GitHubError,
};
use co_run::{
    Host,
    HostedEnd,
    Lanes,
    Runs,
    RunsError,
    What,
};
use jiff::{
    SignedDuration,
    Timestamp,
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
    kernel::{
        FollowError,
        Kernel,
    },
    prs::Hears,
    runqueue::Said,
    watcher::Input,
};

/// What tells the duty that GitHub ended a workflow run which a run of the queue waits for.
pub struct HostedNews {
    runs: Runs,
    bell: Bell,
}

impl HostedNews {
    /// What hears for `runs`, and what the duty takes from it.
    pub fn of(runs: Runs) -> (HostedNews, BellNews) {
        let (bell, rung) = Bell::hung();
        (HostedNews { runs, bell }, rung)
    }
}

impl Hears for HostedNews {
    fn hear(&self, event: &GitHubEvent) {
        let ended = event.kind == Kind::WorkflowRun && !event.going;
        let head = event.head.as_ref().filter(|_| ended);
        if head.is_some_and(|head| self.runs.github(head).exists()) {
            self.bell.ring();
        }
    }
}

/// The duty that tells each run on GitHub's machines how it ended.
pub struct HostedEnds<G> {
    /// What GitHub is asked through.
    pub github: Arc<G>,
    /// The company's settings.
    pub build: Build,
    /// The queue.
    pub runs: Runs,
    /// What [`HostedNews`] heard.
    pub heard: BellNews,
}

/// Why a run does not hear of its end yet.
#[derive(Debug, Error)]
pub enum HostedEndsError {
    /// The settings.
    #[error(transparent)]
    Settings(#[from] ConfigError),
    /// The queue's folder.
    #[error(transparent)]
    Runs(#[from] RunsError),
    /// GitHub.
    #[error(transparent)]
    GitHub(#[from] GitHubError),
}

impl<G: GitHub> HostedEnds<G> {
    /// Tells the run that pushed `commit` how it ended, once GitHub says so.
    fn tell(
        &self,
        lanes: &Lanes,
        (commit, what): &(Sha, What),
    ) -> Result<(), HostedEndsError> {
        let (Some(repo), Some(leaves)) = (&what.repo, lanes.leaving()) else {
            return Ok(());
        };
        let (at, command, github) = ((repo, commit), &what.command, &*self.github);
        let end = if what.github == Some(Host::Linux) {
            let whole = leaves.whole(repo);
            let said = whole.map(|whole| Said::of_whole(whole, at, command, github));
            said.transpose()?.and_then(|said| said.ends(Host::Linux))
        } else {
            let hosted = leaves.hosted(repo);
            let said = hosted.map(|hosted| Said::of_pushed(hosted, at, command, github));
            said.transpose()?.and_then(|said| said.ends(Host::Mac))
        };
        if let Some(end) = end {
            self.runs.ended_on_github(commit, &end)?;
        }
        Ok(())
    }
}

impl<G: GitHub + Send + Sync + 'static> Duty for HostedEnds<G> {
    const NAME: &'static str = "hosted-ends";
    /// GitHub's word may be lost, or come while no daemon runs.
    const EVERY: Duration = Duration::from_secs(300);

    type Told = ();
    type Error = HostedEndsError;

    fn news(&self) -> io::Result<Option<Box<dyn News>>> {
        Ok(self.heard.taken())
    }

    /// One run whose answer does not read keeps none of the others back.
    fn pass(&mut self, (): &mut (), _: Timestamp) -> Result<Vec<Tell>, HostedEndsError> {
        let waiting = self.runs.on_github()?;
        if waiting.is_empty() {
            return Ok(Vec::new());
        }
        let mut told = Ok(());
        if let Some(lanes) = Lanes::if_there(&self.build)? {
            for run in &waiting {
                told = told.and(self.tell(&lanes, run));
            }
        }
        told.map(|()| Vec::new())
    }
}

/// Why a run waits for its end no longer.
#[derive(Debug, Error)]
pub enum Unheard {
    /// Nothing tells of it.
    #[error("nothing tells of GitHub's answer: {0}")]
    Deaf(String),
    /// The time is over.
    #[error("GitHub's machines gave no answer in {0:#}")]
    Late(SignedDuration),
}

/// What waits for the end of one run on GitHub's machines.
pub struct Awaited<'a> {
    file: &'a Path,
    kernel: Kernel,
    heard: mpsc::Receiver<Input>,
}

impl Awaited<'_> {
    /// Hears from now on what comes into `file`, which [`Runs::hears_of`] laid.
    pub fn of(file: &Path) -> Result<Awaited<'_>, Unheard> {
        let (inputs, heard) = mpsc::channel();
        let kernel = Kernel::start(inputs)?;
        kernel.follow(file)?;
        Ok(Awaited {
            file,
            kernel,
            heard,
        })
    }

    /// The end, once it came; refused at `until`, which is `within` after the start.
    pub fn end(
        self,
        until: Timestamp,
        within: SignedDuration,
    ) -> Result<HostedEnd, Unheard> {
        self.kernel.wake_at(Some(until))?;
        loop {
            // It may have come before the first look.
            if let Some(end) = HostedEnd::told(self.file)? {
                return Ok(end);
            }
            match self.heard.recv() {
                Ok(Input::Due) => return Err(Unheard::Late(within)),
                Ok(Input::Stopped(why)) => return Err(Unheard::Deaf(why.to_string())),
                Ok(_) => {}
                Err(why) => return Err(Unheard::Deaf(why.to_string())),
            }
        }
    }
}

impl From<io::Error> for Unheard {
    fn from(error: io::Error) -> Unheard {
        Unheard::Deaf(error.to_string())
    }
}

impl From<FollowError> for Unheard {
    fn from(error: FollowError) -> Unheard {
        Unheard::Deaf(error.to_string())
    }
}

impl From<RunsError> for Unheard {
    fn from(error: RunsError) -> Unheard {
        Unheard::Deaf(error.to_string())
    }
}
