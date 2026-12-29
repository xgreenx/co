//! GitHub Actions as co reads it: runs, jobs and annotations.

use std::fmt;

use co_core::{
    At,
    Conclusion,
    PullRequestRef,
    Sha,
};
use serde::{
    Deserialize,
    Serialize,
};

use crate::github::stamp::Stamp;

/// What GitHub notes on a job that it did not start because of the account's billing. No field tells it from a job whose
/// deployment a person refused, so these words alone decide whether managers are asked to pay and whether it holds a merge.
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
    /// The file name of its workflow, without the ref GitHub writes behind a workflow that another one calls.
    pub fn workflow(&self) -> &str {
        let path = self.path.split('@').next().unwrap_or(&self.path);
        path.rsplit('/').next().unwrap_or(path)
    }

    /// Whether its latest attempt completed.
    pub fn completed(&self) -> bool {
        self.status == RunStatus::Completed
    }

    /// Whether its latest attempt waits for somebody's approval.
    pub fn waits(&self) -> bool {
        self.status == RunStatus::Waiting
    }

    /// Whether its latest attempt completed with a conclusion that fails nothing.
    pub fn passed(&self) -> bool {
        self.completed() && self.conclusion.as_ref().is_some_and(Conclusion::passed)
    }

    /// Why it is no longer the run at `head` that was read at `attempt`.
    pub fn moved(&self, attempt: u32, head: &Sha) -> Vec<String> {
        let mut stops = Vec::new();
        if self.attempt != u64::from(attempt) {
            stops.push(format!(
                "The run is at attempt {} now, not {attempt}.",
                self.attempt
            ));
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
    /// How far it got.
    pub status: RunStatus,
    /// Its conclusion once it ended: [`Conclusion::TimedOut`] where its time limit cut it off.
    pub conclusion: Option<Conclusion>,
    /// When it started; for one that waits, when it was queued.
    pub started: Option<At>,
    /// When it ended.
    pub ended: Option<At>,
}

impl JobAttempt {
    /// Whether it is the job that its workflow names `job`. Once a job with a matrix runs, GitHub writes the matrix's
    /// values after the name, `<job> (<a>, <b>, ...`, and cuts it at a hundred characters; a skipped one has the name alone.
    pub fn is(&self, job: &str) -> bool {
        self.name
            .strip_prefix(job)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with(" ("))
    }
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
    /// The repo it ran from, lowercase; empty once that is gone.
    pub head_repo: String,
    /// Its page.
    pub url: String,
    /// When its latest attempt started.
    pub started: At,
    /// When GitHub last changed it: once it completed, its end.
    pub changed: At,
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
    /// Git's tree of its files.
    pub tree: Sha,
    /// The commit before it on its branch; none for the first.
    pub parent: Option<Sha>,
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
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct Annotation {
    /// How grave it is.
    #[serde(rename = "annotation_level")]
    pub level: AnnotationLevel,
    /// Its message.
    pub message: String,
}

/// How GitHub notes on a job that its time limit cut it off. No field tells it: the job's conclusion says `cancelled`, as for
/// one that a person stopped, and its limit stands in the workflow, behind expressions.
const OVER_TIME: &str = "exceeded the maximum execution time";

impl Annotation {
    /// Whether it says that the time limit cut the job off.
    pub(crate) fn over_time(&self) -> bool {
        self.message.contains(OVER_TIME)
    }

    /// Whether `message`, an annotation's, says GitHub did not start the job because of the account's billing.
    pub fn billing(message: &str) -> bool {
        BILLING.iter().any(|words| message.contains(words))
    }
}

/// How grave an annotation is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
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
    /// `in_progress`.
    InProgress,
    /// `waiting`: a rule holds it, such as a yes that a deployment needs.
    Waiting,
    /// Any other, as GitHub wrote it, such as `queued`.
    Other(String),
}

impl RunStatus {
    const COMPLETED: &str = "completed";
    const IN_PROGRESS: &str = "in_progress";
    const WAITING: &str = "waiting";
}

impl From<String> for RunStatus {
    fn from(text: String) -> Self {
        match text.as_str() {
            Self::COMPLETED => Self::Completed,
            Self::IN_PROGRESS => Self::InProgress,
            Self::WAITING => Self::Waiting,
            _ => Self::Other(text),
        }
    }
}

impl fmt::Display for RunStatus {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Completed => Self::COMPLETED,
            Self::InProgress => Self::IN_PROGRESS,
            Self::Waiting => Self::WAITING,
            Self::Other(text) => text,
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
        matches!(
            self,
            RunEvent::WorkflowDispatch | RunEvent::RepositoryDispatch
        )
    }
}

/// What stands in one issue, and since when.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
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
