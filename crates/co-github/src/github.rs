//! GitHub's reads and writes through `gh`: pull requests, checks, merge states and files. What co reads from GitHub
//! and from a local checkout is one trait: `Gh` answers it live, a test double from maps.

pub mod actions;
pub mod error;
pub mod gh;
mod graphql;
pub mod login;
mod process;
pub mod pull_request;
mod rest;
mod stamp;
pub mod state;

use std::collections::BTreeMap;
use std::path::Path;

use co_core::{PullRequestRef, Repo};

use crate::github::actions::{ActionsRun, Annotation, Issue, IssueText, Job, JobAttempt, WorkflowRun};
use crate::github::error::GitHubError;
use crate::github::pull_request::{
    Activity, Ci, Compare, FileDiff, GitHubReview, Head, LinkState, ListedPr, MergeMethod, MergeMethods, MergeState,
    Merged, Note, PinState, PrState, PullRequest, SearchHit, SearchKind, Settlement,
};

/// A result of a GitHub or git read.
pub type Result<T> = std::result::Result<T, GitHubError>;

/// Each PR's answer.
pub type ByPr<T> = BTreeMap<PullRequestRef, T>;

/// GitHub's pull requests, repositories, checks and runs, and the local checkout's git. Each read answers now; an
/// open PR's file list may be kept for its last base and head.
pub trait GitHub {
    /// The PR `pr` names (a link, a number, a branch, or the checkout's own where None), in `repo` where named.
    fn pull_request(&self, pr: Option<&str>, repo: Option<&Repo>, cwd: &Path) -> Result<PullRequest>;
    /// Open PRs or issues on `owners` that match `flags`, as `gh search` lists them; at most 100.
    fn search(&self, kind: SearchKind, owners: &[&str], flags: &[&str]) -> Result<Vec<SearchHit>>;
    /// Each PR's newest commits, comments and reviews.
    fn activity(&self, prs: &[PullRequestRef]) -> Result<ByPr<Activity>>;
    /// How CI stands on each PR's head; a PR with no commit is left out.
    fn checks(&self, prs: &[PullRequestRef]) -> Result<ByPr<Ci>>;
    /// Each PR's merge state.
    fn merge_states(&self, prs: &[PullRequestRef]) -> Result<ByPr<MergeState>>;
    /// Each PR's head commit and size, its state and opener, and whose review it asks.
    fn heads(&self, prs: &[PullRequestRef]) -> Result<ByPr<Head>>;
    /// Each PR's state.
    fn pr_states(&self, prs: &[PullRequestRef]) -> Result<ByPr<PrState>>;
    /// Each PR's state and opener.
    fn links(&self, prs: &[PullRequestRef]) -> Result<ByPr<LinkState>>;
    /// How each PR merged or closed.
    fn settlements(&self, prs: &[PullRequestRef]) -> Result<ByPr<Settlement>>;
    /// Every path the PR changes at its head, with the old path of each rename.
    fn changed_files(&self, pr: &PullRequest) -> Result<Vec<String>>;
    /// The PR's own file list, at most 3000; a list at that cap is an error.
    fn pr_files(&self, pr: &PullRequestRef) -> Result<Vec<FileDiff>>;
    /// A commit's parents, first parent first.
    fn parents(&self, repo: &Repo, sha: &str) -> Result<Vec<String>>;
    /// The tree of a commit: two commits of one tree hold the same files.
    fn tree(&self, repo: &Repo, sha: &str) -> Result<String>;
    /// The merged PRs GitHub names for a commit.
    fn merged_with(&self, repo: &Repo, sha: &str) -> Result<Vec<Merged>>;
    /// GitHub's compare of `base...head`; a file list at GitHub's cap is an error.
    fn compare(&self, repo: &Repo, base: &str, head: &str) -> Result<Compare>;
    /// Whether `head`'s history holds commit `ancestor`.
    fn contains(&self, repo: &Repo, ancestor: &str, head: &str) -> Result<bool>;
    /// The newest commit `base` and `head` share, as GitHub's compare names it.
    fn merge_base(&self, repo: &Repo, base: &str, head: &str) -> Result<String>;
    /// The PR's commits, oldest first; GitHub lists at most 250.
    fn pr_commits(&self, pr: &PullRequestRef) -> Result<Vec<String>>;
    /// The PR's GitHub reviews, oldest first.
    fn reviews(&self, pr: &PullRequestRef) -> Result<Vec<GitHubReview>>;
    /// The comments on the PR's conversation, oldest first.
    fn conversation(&self, pr: &PullRequestRef) -> Result<Vec<Note>>;
    /// The texts of the PR: its title, description and change, and the reviews and comments, the inline ones too, of the
    /// repository's owner, members and collaborators, and of our App.
    fn pr_text(&self, pr: &PullRequestRef) -> Result<String>;
    /// The merge methods the repo's settings allow.
    fn merge_methods(&self, repo: &Repo) -> Result<MergeMethods>;
    /// The commit a revision names in the checkout, or None.
    fn commit(&self, cwd: &Path, rev: &str) -> Result<Option<String>>;
    /// Whether `commit` is on origin's main, read again after a fetch where it is not.
    fn pin_state(&self, cwd: &Path, commit: &str) -> Result<PinState>;
    /// The checkout's current branch; empty when detached.
    fn current_branch(&self, cwd: &Path) -> Result<String>;
    /// The repo's default branch on GitHub.
    fn repo_default_branch(&self, repo: &Repo) -> Result<String>;
    /// Every workflow run Actions made for a commit, each at its latest attempt.
    fn head_runs(&self, repo: &Repo, sha: &str) -> Result<Vec<ActionsRun>>;
    /// The jobs of a run's latest attempt.
    fn run_jobs(&self, repo: &Repo, run: u64) -> Result<Vec<Job>>;
    /// Every attempt at every job of a run.
    fn job_attempts(&self, repo: &Repo, run: u64) -> Result<Vec<JobAttempt>>;
    /// A job's log, each line led by its timestamp.
    fn job_log(&self, repo: &Repo, job: u64) -> Result<String>;
    /// The newest runs of a workflow file that `event` started, on `branch` where named, newest first.
    fn runs(&self, repo: &Repo, workflow: &str, event: &str, branch: Option<&str>) -> Result<Vec<WorkflowRun>>;
    /// The annotations of a check run.
    fn annotations(&self, repo: &Repo, check_run: u64) -> Result<Vec<Annotation>>;
    /// A file's text at a ref; None when the ref's commit has no such file.
    fn file_text(&self, repo: &Repo, path: &str, git_ref: &str) -> Result<Option<String>>;

    /// The newest open issues with a label that one account opened, newest first.
    fn issues(&self, repo: &Repo, label: &str, creator: &str) -> Result<Vec<Issue>>;

    /// What stands in the issue at `issue`, whose number a pull request could have.
    fn issue_text(&self, issue: &PullRequestRef) -> Result<IssueText>;

    /// Each step of a job by name with its conclusion; two steps of one name are an error.
    fn job_steps(&self, repo: &Repo, job: u64) -> Result<BTreeMap<String, String>>;

    /// The repo's newest 100 PRs in every state, with the first 100 paths each changes.
    fn newest_prs(&self, repo: &Repo) -> Result<Vec<ListedPr>>;
}

/// The one write to GitHub: a merge, on the login that makes it.
pub trait Merger {
    /// Merges `pr` by `method`, which GitHub refuses once its head is no longer `sha`. An error past its deadline
    /// leaves open whether it merged.
    fn merge(&self, pr: &PullRequestRef, sha: &str, method: MergeMethod) -> Result<()>;
}
