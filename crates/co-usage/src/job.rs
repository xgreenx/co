//! What each member's `co agent` jobs spent, one line per job in a log of the member's own.

use std::io;
use std::path::{Path, PathBuf};

use co_sys::PlainFile as _;
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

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

/// The folder of the jobs' logs, `<session>.jsonl` for each session that ran a job.
#[derive(Clone, Debug)]
pub struct Jobs {
    folder: PathBuf,
}

impl Jobs {
    /// The jobs' logs under `state`, the folder the store's daemon keeps its own files in.
    pub fn of(state: &Path) -> Jobs {
        Jobs {
            folder: state.join("jobs"),
        }
    }

    /// The folder.
    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// The log of the jobs `session` ran.
    pub fn log(&self, session: &str) -> PathBuf {
        self.folder.join(format!("{session}.jsonl"))
    }

    /// Adds `job` to the log of `session`: its line in one write, so jobs that end at once each keep their own.
    pub fn add(&self, session: &str, job: &JobSpend) -> io::Result<()> {
        self.log(session).append_line(serde_json::to_vec(job)?)
    }
}
