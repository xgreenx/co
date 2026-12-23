//! GitHub Actions as co reads it: runs, jobs and annotations.

use std::fmt;
use std::str::FromStr;

use co_core::{At, Sha};
use serde::Deserialize;

use crate::github::stamp::Stamp;

/// The conclusions of a completed run that fail nothing.
const PASSED: [Conclusion; 3] = [Conclusion::Success, Conclusion::Skipped, Conclusion::Neutral];

/// What GitHub's annotation says on a job it did not start because of the account's billing.
const BILLING: [&str; 2] = ["spending limit", "account payments have failed"];

/// A workflow run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActionsRun {
    /// Its workflow file.
    pub path: String,
    /// The repo it ran from, lowercase.
    pub head_repo: String,
    /// The branch it ran from.
    pub head_branch: String,
    /// Its commit.
    pub head_sha: Sha,
    /// Its latest attempt's status.
    pub status: String,
    /// Once completed, its conclusion.
    pub conclusion: Option<Conclusion>,
    /// The event that started it: `pull_request`, `push`, `workflow_dispatch`…
    pub event: String,
    /// GitHub's id, in the order runs are made.
    pub id: u64,
    /// Its latest attempt, counted from 1.
    pub attempt: u64,
}

impl ActionsRun {
    /// Whether its latest attempt completed.
    pub fn completed(&self) -> bool {
        self.status == "completed"
    }

    /// Whether its latest attempt completed with a conclusion that fails nothing.
    pub fn passed(&self) -> bool {
        self.completed()
            && self
                .conclusion
                .as_ref()
                .is_some_and(|conclusion| PASSED.contains(conclusion))
    }

    /// How it stands, as a refusal or a notice names it: its conclusion once completed, else its status.
    pub fn state(&self) -> String {
        match &self.conclusion {
            Some(conclusion) if self.completed() => conclusion.to_string(),
            _ => self.status.clone(),
        }
    }
}

/// A job of a run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Job {
    /// GitHub's id, which is its check run's.
    pub id: u64,
    /// Its name.
    pub name: String,
    /// Its status.
    pub status: String,
}

/// One attempt at a job of a run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JobAttempt {
    /// The job's name.
    pub name: String,
    /// The run's attempt it belongs to, from 1. A re-run lists a job it kept again, as it ended.
    pub attempt: u64,
    /// Whether GitHub gave it a machine. One that waited too long for it ends as cancelled without any.
    pub machine: bool,
    /// Its conclusion once it ended.
    pub conclusion: Option<Conclusion>,
}

/// One run of a workflow file as its runs list gives it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkflowRun {
    /// GitHub's id; a re-run keeps it.
    pub id: u64,
    /// The workflow file.
    pub workflow: String,
    /// Its page.
    pub url: String,
    /// When its latest attempt started.
    pub started: At,
    /// Once that completed, its conclusion.
    pub conclusion: Option<Conclusion>,
    /// Its latest attempt, from 1.
    pub attempt: u64,
}

/// One annotation of a check run.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Annotation {
    /// `notice`, `warning` or `failure`.
    #[serde(rename = "annotation_level")]
    pub level: String,
    /// Its message.
    pub message: String,
}

impl Annotation {
    /// Whether `message`, an annotation's, says GitHub did not start the job because of the account's billing.
    pub fn billing(message: &str) -> bool {
        BILLING.iter().any(|words| message.contains(words))
    }
}

/// How a completed run ended, as GitHub's `conclusion` names it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(try_from = "String")]
pub enum Conclusion {
    /// `success`.
    Success,
    /// `failure`.
    Failure,
    /// `neutral`.
    Neutral,
    /// `cancelled`.
    Cancelled,
    /// `skipped`.
    Skipped,
    /// `timed_out`.
    TimedOut,
    /// `action_required`.
    ActionRequired,
    /// `stale`.
    Stale,
    /// `startup_failure`: GitHub did not start the run, as for a workflow file it refuses.
    StartupFailure,
    /// A conclusion this list does not name, as GitHub wrote it.
    Other(String),
}

/// GitHub gave a run no conclusion: it has not completed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("a run with no conclusion")]
pub struct Unconcluded;

impl FromStr for Conclusion {
    type Err = Unconcluded;

    fn from_str(text: &str) -> Result<Conclusion, Unconcluded> {
        Ok(match text {
            "" => return Err(Unconcluded),
            "success" => Conclusion::Success,
            "failure" => Conclusion::Failure,
            "neutral" => Conclusion::Neutral,
            "cancelled" => Conclusion::Cancelled,
            "skipped" => Conclusion::Skipped,
            "timed_out" => Conclusion::TimedOut,
            "action_required" => Conclusion::ActionRequired,
            "stale" => Conclusion::Stale,
            "startup_failure" => Conclusion::StartupFailure,
            other => Conclusion::Other(other.to_owned()),
        })
    }
}

impl TryFrom<String> for Conclusion {
    type Error = Unconcluded;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        text.parse()
    }
}

impl fmt::Display for Conclusion {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Conclusion::Success => "success",
            Conclusion::Failure => "failure",
            Conclusion::Neutral => "neutral",
            Conclusion::Cancelled => "cancelled",
            Conclusion::Skipped => "skipped",
            Conclusion::TimedOut => "timed_out",
            Conclusion::ActionRequired => "action_required",
            Conclusion::Stale => "stale",
            Conclusion::StartupFailure => "startup_failure",
            Conclusion::Other(text) => text,
        })
    }
}

/// What stands in one issue, and since when.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct IssueText {
    /// When it was opened.
    #[serde(rename = "created_at", deserialize_with = "Stamp::at")]
    pub opened: At,
    /// Its text.
    #[serde(default)]
    pub body: Option<String>,
}

/// One issue as a repository's issues list gives it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Issue {
    /// Its number.
    pub number: u64,
    /// Its page.
    pub url: String,
}
