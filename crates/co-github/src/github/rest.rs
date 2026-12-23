//! GitHub's REST answers, each read into the fields co takes from it. A field GitHub leaves null or out where it has
//! nothing to say is an `Option`; an answer without any other field is refused.

use co_core::{Repo, Sha};
use serde::Deserialize;
use serde::de::IgnoredAny;

use crate::github::actions::{ActionsRun, Conclusion, Issue, JobAttempt, RunEvent, RunStand, RunStatus, WorkflowRun};
use crate::github::graphql::{Author, Post};
use crate::github::pull_request::{Association, Compare, FileDiff, GitHubReview, MergeMethods, Note};
use crate::github::stamp::Stamp;
use crate::github::state::ReviewState;

/// A commit by its sha: a parent, a PR's head, a line of a PR's commits.
#[derive(Debug, Deserialize)]
pub(crate) struct CommitName {
    pub(crate) sha: Sha,
}

/// A commit as git holds it.
#[derive(Debug, Deserialize)]
pub(crate) struct GitCommit {
    pub(crate) parents: Vec<CommitName>,
}

/// A repository.
#[derive(Debug, Deserialize)]
pub(crate) struct Repository {
    pub(crate) default_branch: String,
}

/// A repository's merge settings, which GitHub shows only an account that may change them.
#[derive(Debug, Deserialize)]
pub(crate) struct MergeSettings {
    allow_rebase_merge: Option<bool>,
    allow_merge_commit: Option<bool>,
    allow_squash_merge: Option<bool>,
}

impl From<MergeSettings> for MergeMethods {
    /// A setting GitHub does not show reads as off.
    fn from(settings: MergeSettings) -> Self {
        Self {
            rebase: settings.allow_rebase_merge.unwrap_or_default(),
            merge: settings.allow_merge_commit.unwrap_or_default(),
            squash: settings.allow_squash_merge.unwrap_or_default(),
        }
    }
}

/// How a compare's head stands to its base.
#[derive(Debug, Deserialize)]
pub(crate) struct Standing {
    pub(crate) status: Side,
}

/// A compare's `status`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Side {
    /// The head holds the base and more.
    Ahead,
    /// Both are one commit.
    Identical,
    /// The head lacks commits of the base.
    #[serde(other)]
    Lacking,
}

/// The commit a compare's sides share.
#[derive(Debug, Deserialize)]
pub(crate) struct MergeBase {
    pub(crate) merge_base_commit: CommitName,
}

/// A compare.
#[derive(Debug, Deserialize)]
pub(crate) struct Compared {
    files: Vec<FileDiff>,
    merge_base_commit: CommitName,
}

impl From<Compared> for Compare {
    fn from(compared: Compared) -> Self {
        Self {
            files: compared.files,
            merge_base: compared.merge_base_commit.sha.into(),
        }
    }
}

/// A PR.
#[derive(Debug, Deserialize)]
pub(crate) struct Pull {
    pub(crate) title: String,
    pub(crate) head: CommitName,
    /// Its description, by whoever opened it.
    #[serde(flatten)]
    pub(crate) written: Written,
}

/// What an account wrote on a PR: its description, a review or a comment.
#[derive(Debug, Deserialize)]
pub(crate) struct Written {
    /// None for a deleted account.
    user: Option<Author>,
    author_association: Option<Association>,
    pub(crate) body: Option<String>,
}

impl Written {
    /// Whether one of the repository's own people or our App wrote it; not for an author GitHub doesn't name. GitHub
    /// calls our App, through which the members write, no member of the repository.
    pub(crate) fn ours(&self) -> bool {
        self.author_association.is_some_and(Association::inside)
            || self.user.as_ref().is_some_and(|user| user.login.is_app())
    }
}

/// A review of a PR.
#[derive(Debug, Deserialize)]
pub(crate) struct Review {
    id: u64,
    /// None once GitHub dropped the commit after a force-push.
    commit_id: Option<String>,
    state: ReviewState,
    /// None for a pending review.
    submitted_at: Option<Stamp>,
    #[serde(flatten)]
    written: Written,
}

impl From<Review> for GitHubReview {
    fn from(review: Review) -> Self {
        let Written {
            user,
            author_association,
            body,
        } = review.written;
        Self {
            commit: review.commit_id.unwrap_or_default(),
            body: body.unwrap_or_default(),
            state: review.state,
            bot: user.as_ref().is_some_and(Author::bot),
            author: user.map(|user| user.login.to_string()).unwrap_or_default(),
            association: author_association.unwrap_or_default(),
            id: review.id,
            at: review.submitted_at.map(|stamp| stamp.0),
        }
    }
}

/// A comment on a PR's conversation.
#[derive(Debug, Deserialize)]
pub(crate) struct Comment {
    created_at: Stamp,
    html_url: String,
    #[serde(flatten)]
    written: Written,
}

impl From<Comment> for Note {
    fn from(comment: Comment) -> Self {
        let body = comment.written.body.unwrap_or_default();
        Note::from(Post {
            says: !body.trim().is_empty(),
            author: comment.written.user,
            association: comment.written.author_association.unwrap_or_default(),
            at: comment.created_at,
            url: comment.html_url,
            body,
        })
    }
}

/// An issue of a repository's list, which holds its PRs too.
#[derive(Debug, Deserialize)]
pub(crate) struct ListedIssue {
    number: u64,
    html_url: String,
    pull_request: Option<IgnoredAny>,
}

impl ListedIssue {
    /// Whether it is a PR.
    pub(crate) fn is_pr(&self) -> bool {
        self.pull_request.is_some()
    }

    /// Whether its page is the one of its number in `repo`, which GitHub names in the repo's own case.
    pub(crate) fn of(&self, repo: &Repo) -> bool {
        let page = format!("https://github.com/{repo}/issues/{}", self.number);
        self.html_url.eq_ignore_ascii_case(&page)
    }
}

impl From<ListedIssue> for Issue {
    fn from(issue: ListedIssue) -> Self {
        Self {
            number: issue.number,
            url: issue.html_url,
        }
    }
}

/// One page of workflow runs.
#[derive(Debug, Deserialize)]
pub(crate) struct Runs {
    pub(crate) workflow_runs: Vec<Run>,
}

/// The repo a run came from.
#[derive(Debug, Deserialize)]
struct RepoName {
    full_name: String,
}

/// A workflow run, at its latest attempt.
#[derive(Debug, Deserialize)]
pub(crate) struct Run {
    id: u64,
    html_url: String,
    path: String,
    /// None once the fork it came from is gone.
    head_repository: Option<RepoName>,
    /// None for a run of no branch.
    head_branch: Option<String>,
    head_sha: Sha,
    event: RunEvent,
    status: RunStatus,
    conclusion: Option<Conclusion>,
    run_attempt: u64,
    run_started_at: Stamp,
}

impl Run {
    /// It as a run of the file `workflow`.
    pub(crate) fn of(self, workflow: &str) -> WorkflowRun {
        WorkflowRun {
            id: self.id,
            workflow: workflow.to_owned(),
            url: self.html_url,
            started: self.run_started_at.0,
            conclusion: self.conclusion,
            attempt: self.run_attempt,
        }
    }
}

/// A person's answer to the jobs of a run that waited for one.
#[derive(Debug, Deserialize)]
pub(crate) struct Approval {
    state: ApprovalState,
    /// None for an account since deleted.
    user: Option<Author>,
}

/// What the person said.
#[derive(Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum ApprovalState {
    Approved,
    Rejected,
    #[serde(other)]
    Other,
}

impl Run {
    /// How it ended; none while its latest attempt goes on.
    pub(crate) fn ended(&self) -> Option<Conclusion> {
        (self.status == RunStatus::Completed).then(|| self.conclusion.clone())?
    }
}

impl RunStand {
    /// The run that `ended` so, and `waits` for an approval or not, with the `answers` given.
    pub(crate) fn of(ended: Option<Conclusion>, waits: bool, answers: Vec<Approval>) -> RunStand {
        let (mut approved, mut rejected) = (Vec::new(), Vec::new());
        for Approval { state, user } in answers {
            let by = user.map(|user| user.login.to_string()).unwrap_or_default();
            match state {
                ApprovalState::Approved => approved.push(by),
                ApprovalState::Rejected => rejected.push(by),
                ApprovalState::Other => {}
            }
        }
        RunStand {
            waits,
            approved,
            rejected,
            ended,
        }
    }
}

impl From<Run> for ActionsRun {
    fn from(run: Run) -> Self {
        Self {
            path: run.path,
            head_repo: run
                .head_repository
                .map(|repo| repo.full_name.to_lowercase())
                .unwrap_or_default(),
            head_branch: run.head_branch.unwrap_or_default(),
            head_sha: run.head_sha,
            status: run.status,
            conclusion: run.conclusion,
            event: run.event,
            id: run.id,
            attempt: run.run_attempt,
        }
    }
}

/// One page of a run's jobs.
#[derive(Debug, Deserialize)]
pub(crate) struct Jobs {
    pub(crate) jobs: Vec<RunJob>,
}

/// One attempt at a job.
#[derive(Debug, Deserialize)]
pub(crate) struct RunJob {
    pub(crate) id: u64,
    name: String,
    conclusion: Option<Conclusion>,
    run_attempt: u64,
    /// None or 0 until a machine takes it.
    runner_id: Option<u64>,
    #[serde(default)]
    pub(crate) steps: Vec<Step>,
}

impl From<RunJob> for JobAttempt {
    fn from(job: RunJob) -> Self {
        Self {
            name: job.name,
            attempt: job.run_attempt,
            machine: job.runner_id.is_some_and(|runner| runner != 0),
            conclusion: job.conclusion,
        }
    }
}

/// A step of a job.
#[derive(Debug, Deserialize)]
pub(crate) struct Step {
    pub(crate) name: String,
    /// None until it ends.
    pub(crate) conclusion: Option<String>,
}
