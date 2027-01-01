//! What each member's jobs of a model spent, one line per job in a log of the member's own: those of `co agent`, and each question
//! of the looks for the memories that fit its steps.

use std::{
    io,
    path::{
        Path,
        PathBuf,
    },
};

use co_sys::PlainFile as _;
use jiff::Timestamp;
use serde::{
    Deserialize,
    Serialize,
};

use crate::tokens::Tokens;

/// One job a member ran: when it ended, its model, and what it spent.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct JobSpend {
    /// When it ended.
    pub at: Timestamp,
    /// The model it ran on, by its id in a model call.
    pub model: String,
    /// Every model's tokens over the job, at the cost claude counted, its web searches' fee included.
    #[serde(flatten)]
    pub tokens: Tokens,
    /// Its web searches.
    pub searches: u64,
}

impl JobSpend {
    /// Adds it to `log`: its line in one write, so jobs that end at once each keep their own.
    pub fn add_to(&self, log: &Path) -> io::Result<()> {
        log.append_line(serde_json::to_vec(self)?)
    }
}

/// The folder of the jobs' logs, `<session>.jsonl` for each session that ran a job.
#[derive(Clone, Debug)]
pub struct Jobs {
    folder: PathBuf,
    /// Where versions up to 0.8 wrote them.
    before: PathBuf,
}

impl Jobs {
    /// The jobs' logs under `members`, the folder that members' commands keep their files in. What versions up to 0.8
    /// wrote is read under `state`, the daemon's own.
    pub fn of(members: &Path, state: &Path) -> Jobs {
        Jobs {
            folder: members.join("jobs"),
            before: state.join("jobs"),
        }
    }

    /// The folders that are read.
    pub fn folders(&self) -> [&Path; 2] {
        [&self.before, &self.folder]
    }

    /// The log that the jobs of `session` are added to.
    pub fn log(&self, session: &str) -> PathBuf {
        self.folder.join(Jobs::name(session))
    }

    /// The logs of the jobs `session` ran.
    pub fn logs(&self, session: &str) -> [PathBuf; 2] {
        self.folders()
            .map(|folder| folder.join(Jobs::name(session)))
    }

    fn name(session: &str) -> String {
        format!("{session}.jsonl")
    }

    /// Adds `job` to the log of `session`.
    pub fn add(&self, session: &str, job: &JobSpend) -> io::Result<()> {
        job.add_to(&self.log(session))
    }
}
