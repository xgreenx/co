//! GitHub Actions as co reads it: runs, jobs and annotations.

use std::fmt;
use std::str::FromStr;

use co_core::{At, PullRequestRef, Sha};
use serde::{Deserialize, Deserializer};

use crate::github::stamp::Stamp;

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
    pub status: RunStatus,
    /// Once completed, its conclusion.
    pub conclusion: Option<Conclusion>,
    /// The event that started it.
    pub event: RunEvent,
    /// GitHub's id, in the order runs are made.
    pub id: u64,
    /// Its latest attempt, counted from 1.
    pub attempt: u64,
}

/// Whether a workflow run waits on somebody, who answered, and how it ended.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RunStand {
    /// Whether one of its jobs waits for a person's approval.
    pub waits: bool,
    /// Who approved one of its jobs, each once per approval.
    pub approved: Vec<String>,
    /// Who rejected one.
    pub rejected: Vec<String>,
    /// How its latest attempt ended; none while it goes on.
    pub ended: Option<Conclusion>,
}

impl ActionsRun {
    /// Whether its latest attempt completed.
    pub fn completed(&self) -> bool {
        self.status == RunStatus::Completed
    }

    /// Whether its latest attempt waits for somebody's approval.
    pub fn waits(&self) -> bool {
        matches!(&self.status, RunStatus::Open(status) if status == "waiting")
    }

    /// Whether its latest attempt completed with a conclusion that fails nothing.
    pub fn passed(&self) -> bool {
        self.completed() && self.conclusion.as_ref().is_some_and(Conclusion::passed)
    }

    /// Why it is no longer the run at `head` that was read at `attempt`.
    pub fn moved(&self, attempt: u32, head: &Sha) -> Vec<String> {
        let mut stops = Vec::new();
        if self.attempt != u64::from(attempt) {
            stops.push(format!("The run is at attempt {} now, not {attempt}.", self.attempt));
        }
        if self.head_sha != *head {
            stops.push(format!("The run is of {}, not of {head}.", self.head_sha));
        }
        stops
    }

    /// How it stands, as a refusal or a notice names it: its conclusion once completed, else its status.
    pub fn state(&self) -> String {
        match &self.conclusion {
            Some(conclusion) if self.completed() => conclusion.to_string(),
            _ => self.status.to_string(),
        }
    }
}

/// One attempt at a job of a run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JobAttempt {
    /// GitHub's id, which its log and its check run have.
    pub id: u64,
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
    /// Its commit.
    pub head: Sha,
    /// Its page.
    pub url: String,
    /// When its latest attempt started.
    pub started: At,
    /// Once that completed, its conclusion.
    pub conclusion: Option<Conclusion>,
    /// Its latest attempt, from 1.
    pub attempt: u64,
}

/// A commit of a branch and the pull request that brought it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Landed {
    /// The commit.
    pub commit: Sha,
    /// The pull request; none for a commit pushed without one.
    pub pr: Option<PullRequestRef>,
}

impl fmt::Display for Landed {
    /// The pull request's link, else the commit.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.pr {
            Some(pr) => pr.fmt(f),
            None => self.commit.fmt(f),
        }
    }
}

/// One annotation of a check run.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Annotation {
    /// How grave it is.
    #[serde(rename = "annotation_level")]
    pub level: AnnotationLevel,
    /// Its message.
    pub message: String,
}

impl Annotation {
    /// Whether `message`, an annotation's, says GitHub did not start the job because of the account's billing.
    pub fn billing(message: &str) -> bool {
        BILLING.iter().any(|words| message.contains(words))
    }
}

/// How grave an annotation is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnnotationLevel {
    /// `failure`.
    Failure,
    /// Any other, such as `warning` or `notice`.
    #[serde(other)]
    Lesser,
}

/// How far a run got, as GitHub's `status` names it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(from = "String")]
pub enum RunStatus {
    /// `completed`.
    Completed,
    /// Any other, as GitHub wrote it: `queued`, `in_progress`, `waiting`…
    Open(String),
}

impl RunStatus {
    const COMPLETED: &str = "completed";
}

impl From<String> for RunStatus {
    fn from(text: String) -> Self {
        match text.as_str() {
            Self::COMPLETED => Self::Completed,
            _ => Self::Open(text),
        }
    }
}

impl fmt::Display for RunStatus {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Completed => Self::COMPLETED,
            Self::Open(text) => text,
        })
    }
}

/// What started a run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunEvent {
    /// `pull_request`: a pull request opened or got a commit.
    PullRequest,
    /// `workflow_dispatch`: started by hand, with inputs that GitHub doesn't tell again.
    WorkflowDispatch,
    /// `repository_dispatch`: started by another program, with a payload that GitHub doesn't tell again.
    RepositoryDispatch,
    /// Any other, such as `push`.
    #[serde(other)]
    Other,
}

impl RunEvent {
    /// Whether the run was given something that GitHub doesn't tell.
    pub fn hides_inputs(self) -> bool {
        matches!(self, RunEvent::WorkflowDispatch | RunEvent::RepositoryDispatch)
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

impl Conclusion {
    /// Whether it fails nothing.
    pub fn passed(&self) -> bool {
        matches!(self, Self::Success | Self::Skipped | Self::Neutral)
    }

    /// Whether it turns a pull request's checks red.
    pub fn failed(&self) -> bool {
        matches!(
            self,
            Self::Failure | Self::TimedOut | Self::Cancelled | Self::ActionRequired | Self::StartupFailure
        )
    }

    /// GraphQL's spelling of it, in uppercase; none for a check that runs.
    pub(crate) fn uppercase<'de, D: Deserializer<'de>>(found: D) -> Result<Option<Self>, D::Error> {
        let text = Option::<String>::deserialize(found)?;
        Ok(text.and_then(|text| text.to_lowercase().parse().ok()))
    }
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
