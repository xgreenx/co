//! GitHub's REST answers, each read into the fields co takes from it. A field GitHub leaves null or out where it has
//! nothing to say is an `Option`; an answer without any other field is refused.

use serde::Deserialize;
use serde::de::IgnoredAny;

use crate::github::actions::{ActionsRun, Conclusion, Issue, Job, JobAttempt, WorkflowRun};
use crate::github::graphql::{Author, Post};
use crate::github::pull_request::{Compare, FileDiff, GitHubReview, MergeMethods, Merged, Note, PrFile, member};
use crate::github::stamp::Stamp;
use crate::github::state::ReviewState;

/// A commit by its sha: a parent, a PR's head, a line of a PR's commits.
#[derive(Debug, Deserialize)]
pub(crate) struct CommitName {
    pub(crate) sha: String,
}

/// A commit as git holds it.
#[derive(Debug, Deserialize)]
pub(crate) struct GitCommit {
    pub(crate) parents: Vec<CommitName>,
    pub(crate) tree: CommitName,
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
    pub(crate) status: String,
}

/// The commit a compare's sides share.
#[derive(Debug, Deserialize)]
pub(crate) struct MergeBase {
    pub(crate) merge_base_commit: CommitName,
}

/// A compare.
#[derive(Debug, Deserialize)]
pub(crate) struct Compared {
    status: String,
    files: Vec<FileDiff>,
    merge_base_commit: CommitName,
}

impl From<Compared> for Compare {
    fn from(compared: Compared) -> Self {
        Self {
            status: compared.status,
            files: compared.files,
            merge_base: compared.merge_base_commit.sha,
        }
    }
}

/// A file of a PR's own list.
#[derive(Debug, Deserialize)]
pub(crate) struct ListedFile {
    filename: String,
    previous_filename: Option<String>,
}

impl From<ListedFile> for PrFile {
    fn from(file: ListedFile) -> Self {
        Self(file.filename, file.previous_filename)
    }
}

/// The branch a PR merges into.
#[derive(Debug, Deserialize)]
struct Base {
    #[serde(rename = "ref")]
    branch: String,
}

/// A PR.
#[derive(Debug, Deserialize)]
pub(crate) struct Pull {
    pub(crate) title: String,
    pub(crate) body: Option<String>,
    pub(crate) head: CommitName,
    base: Base,
    merged_at: Option<Stamp>,
    merge_commit_sha: Option<String>,
}

impl Pull {
    /// It as a merged PR; none while it is not.
    pub(crate) fn merged(self) -> Option<Merged> {
        self.merged_at.map(|_| Merged {
            commit: self.merge_commit_sha.unwrap_or_default(),
            base: self.base.branch,
            head_sha: self.head.sha,
        })
    }
}

/// What an account wrote on a PR: a review or a comment.
#[derive(Debug, Deserialize)]
pub(crate) struct Written {
    /// None for a deleted account.
    user: Option<Author>,
    author_association: Option<String>,
    body: Option<String>,
}

impl Written {
    /// Its text, where one of the repository's own people or our App wrote it. GitHub calls our App, through which the
    /// members write, no member of the repository.
    pub(crate) fn ours(self) -> Option<String> {
        let app = |user: &Author| user.bot() && user.login.is_app();
        let ours = self.author_association.as_deref().is_some_and(member) || self.user.as_ref().is_some_and(app);
        self.body.filter(|_| ours)
    }
}

/// A review of a PR.
#[derive(Debug, Deserialize)]
pub(crate) struct Review {
    id: u64,
    /// None once GitHub dropped the commit after a force-push.
    commit_id: Option<String>,
    state: ReviewState,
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
    pub(crate) fn of(&self, repo: &str) -> bool {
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
    head_sha: String,
    event: String,
    status: String,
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
    id: u64,
    name: String,
    status: String,
    conclusion: Option<Conclusion>,
    run_attempt: u64,
    /// None or 0 until a machine takes it.
    runner_id: Option<u64>,
    #[serde(default)]
    pub(crate) steps: Vec<Step>,
}

impl From<RunJob> for Job {
    fn from(job: RunJob) -> Self {
        Self {
            id: job.id,
            name: job.name,
            status: job.status,
        }
    }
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
