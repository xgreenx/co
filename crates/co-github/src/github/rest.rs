//! GitHub's REST answers, each read into the fields co takes from it. A field GitHub leaves null or out where it has
//! nothing to say is an `Option`; an answer without any other field is refused.

use co_core::{
    Conclusion,
    PrState,
    PullRequestRef,
    Repo,
    Sha,
};
use serde::{
    Deserialize,
    de::IgnoredAny,
};

use crate::github::{
    actions::{
        ActionsRun,
        Issue,
        JobAttempt,
        RunEvent,
        RunStand,
        RunStatus,
        WorkflowRun,
    },
    graphql::{
        Author,
        Post,
    },
    pull_request::{
        AtLine,
        Compare,
        FileDiff,
        GitHubReview,
        Note,
        Spoken,
        WrittenBy,
    },
    stamp::Stamp,
    state::ReviewState,
};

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

/// A PR as GitHub's list of PRs names it.
#[derive(Debug, Deserialize)]
pub(crate) struct Listed {
    pub(crate) html_url: PullRequestRef,
}

/// A repository.
#[derive(Debug, Deserialize)]
pub(crate) struct Repository {
    pub(crate) default_branch: String,
}

/// A repository, as far as who may read it.
#[derive(Debug, Deserialize)]
pub(crate) struct Visibility {
    pub(crate) private: bool,
}

/// A rule of a ruleset that applies to a branch.
#[derive(Debug, Deserialize)]
pub(crate) struct BranchRule {
    #[serde(rename = "type")]
    pub(crate) _kind: String,
}

/// A branch, as far as its protection.
#[derive(Debug, Deserialize)]
pub(crate) struct Branch {
    pub(crate) protected: bool,
}

/// How a compare's head stands to its base.
#[derive(Debug, Deserialize)]
pub(crate) struct Standing {
    pub(crate) status: Side,
}

/// How many commits a compare's head has that its base lacks.
#[derive(Debug, Deserialize)]
pub(crate) struct Ahead {
    pub(crate) ahead_by: u64,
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

/// How a PR stands: what a merge or an approval is judged by.
#[derive(Debug, Deserialize)]
pub(crate) struct Pulled {
    /// Open or closed: [`Pulled::merged`] tells a merged one.
    pub(crate) state: PrState,
    pub(crate) merged: bool,
    /// None while it isn't merged, and for a deleted account.
    pub(crate) merged_by: Option<Author>,
    /// The commit it was merged by; of an open one it is a merge that GitHub tried.
    #[serde(default)]
    pub(crate) merge_commit_sha: Option<Sha>,
    /// When it was merged.
    #[serde(default)]
    pub(crate) merged_at: Option<Stamp>,
    /// How many commits it has.
    #[serde(default)]
    pub(crate) commits: usize,
    /// What GitHub says of its merge.
    pub(crate) mergeable_state: MergeableState,
    pub(crate) draft: bool,
    /// Who opened it; none for a deleted account.
    pub(crate) user: Option<Author>,
    /// Its id for GraphQL.
    pub(crate) node_id: String,
    pub(crate) head: PulledHead,
    pub(crate) base: BaseName,
}

impl Pulled {
    /// The line that signs its squash off for the App, whom GitHub makes the author where it opened the PR; none where
    /// anybody else did, whose own word it is.
    pub(crate) fn app_sign_off(&self) -> Option<String> {
        let Author { login, id, .. } = self.user.as_ref()?;
        let id = id.filter(|_| login.is_app())?;
        Some(format!(
            "Signed-off-by: {login} <{id}+{login}@users.noreply.github.com>"
        ))
    }
}

/// What the REST API says of a PR's merge.
#[derive(Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum MergeableState {
    /// It merges.
    Clean,
    /// It merges, and a hook of the server runs first.
    HasHooks,
    /// It merges, with a check failing or running that no rule asks for.
    Unstable,
    /// A rule of the branch holds it back.
    Blocked,
    /// A rule asks for its base merged in first.
    Behind,
    /// It conflicts with its base.
    Dirty,
    /// GitHub is working it out.
    Unknown,
    /// Any other, as GitHub wrote it.
    #[serde(untagged)]
    Other(String),
}

/// The commit a PR ends at, and where its branch lies.
#[derive(Debug, Deserialize)]
pub(crate) struct PulledHead {
    pub(crate) sha: Sha,
    /// The repository of the branch; none once a fork is deleted.
    #[serde(default)]
    pub(crate) repo: Option<HeadRepo>,
}

/// The repository a PR's branch lies in.
#[derive(Debug, Deserialize)]
pub(crate) struct HeadRepo {
    pub(crate) full_name: Repo,
}

/// The branch a PR goes into.
#[derive(Debug, Deserialize)]
pub(crate) struct BaseName {
    #[serde(rename = "ref")]
    pub(crate) name: String,
}

/// What an account wrote on a PR: its description, a review or a comment.
#[derive(Debug, Deserialize)]
pub(crate) struct Written {
    #[serde(flatten)]
    writer: WrittenBy,
    pub(crate) body: Option<String>,
}

impl Written {
    /// Whether one of the repository's own people or our App wrote it.
    pub(crate) fn ours(&self) -> bool {
        self.writer.inside()
    }
}

/// A review of a PR.
#[derive(Debug, Deserialize)]
pub(crate) struct Review {
    id: u64,
    /// None once GitHub dropped the commit after a force-push.
    commit_id: Option<Sha>,
    state: ReviewState,
    /// None for a pending review.
    submitted_at: Option<Stamp>,
    #[serde(flatten)]
    written: Written,
}

impl From<Review> for GitHubReview {
    fn from(review: Review) -> Self {
        let Written { writer, body } = review.written;
        let bot = writer.bot();
        Self {
            commit: review.commit_id,
            body: body.unwrap_or_default(),
            state: review.state,
            bot,
            association: writer.association(),
            author: writer
                .user
                .map(|user| user.login.to_string())
                .unwrap_or_default(),
            id: review.id,
            at: review.submitted_at.map(|stamp| stamp.0),
        }
    }
}

/// A comment on a PR's conversation, or what one on a line of its change shares with it.
#[derive(Debug, Deserialize)]
pub(crate) struct Comment {
    created_at: Stamp,
    /// The time of its last edit; of one never edited, when it was written.
    updated_at: Stamp,
    html_url: String,
    #[serde(flatten)]
    written: Written,
}

impl From<Comment> for Note {
    fn from(comment: Comment) -> Self {
        let Written { writer, body } = comment.written;
        let body = body.unwrap_or_default();
        let is_edited = comment.updated_at.0 > comment.created_at.0;
        Note::from(Post {
            says: !body.trim().is_empty(),
            association: writer.association(),
            author: writer.user,
            at: comment.created_at,
            edited: is_edited.then_some(comment.updated_at),
            url: comment.html_url,
            body,
        })
    }
}

/// A comment on a line of a PR's change.
#[derive(Debug, Deserialize)]
pub(crate) struct Inline {
    pull_request_review_id: Option<u64>,
    /// Its number, and that of the one that it answers.
    #[serde(default)]
    id: Option<u64>,
    #[serde(default)]
    in_reply_to_id: Option<u64>,
    path: String,
    /// None once a push took the line away, and for a comment on the whole file.
    line: Option<u64>,
    #[serde(flatten)]
    comment: Comment,
}

impl From<Inline> for Spoken {
    /// Its words begin with the place that they are about.
    fn from(inline: Inline) -> Self {
        let place = match inline.line {
            Some(line) => format!("{}:{line}", inline.path),
            None => inline.path.clone(),
        };
        let path = inline.path;
        let thread = inline.in_reply_to_id.or(inline.id);
        let note = Note::from(inline.comment);
        Spoken {
            review: inline.pull_request_review_id,
            at_line: thread.map(|thread| AtLine { path, thread }),
            note: Note {
                text: format!("{place}: {}", note.text),
                ..note
            },
        }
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
    pub(crate) id: u64,
    pub(crate) html_url: String,
    path: String,
    /// None once the fork it came from is gone.
    head_repository: Option<RepoName>,
    /// None for a run of no branch.
    pub(crate) head_branch: Option<String>,
    pub(crate) head_sha: Sha,
    event: RunEvent,
    status: RunStatus,
    conclusion: Option<Conclusion>,
    pub(crate) run_attempt: u64,
    run_started_at: Stamp,
    updated_at: Stamp,
}

impl Run {
    /// It as a run of the file `workflow`.
    pub(crate) fn of(self, workflow: &str) -> WorkflowRun {
        WorkflowRun {
            id: self.id,
            workflow: workflow.to_owned(),
            event: self.event,
            head_repo: self.head_repo(),
            head: self.head_sha,
            url: self.html_url,
            started: self.run_started_at.0,
            changed: self.updated_at.0,
            conclusion: self.conclusion,
            attempt: self.run_attempt,
        }
    }
}

/// A person's answer to the jobs of a run that waited for one.
#[derive(Debug, Deserialize)]
pub(crate) struct Approval {
    pub(crate) environments: Vec<EnvironmentName>,
    pub(crate) state: ApprovalState,
    /// None for an account since deleted.
    pub(crate) user: Option<Author>,
}

/// An environment by its name.
#[derive(Debug, Deserialize)]
pub(crate) struct EnvironmentName {
    pub(crate) name: String,
}

/// What the person said.
#[derive(Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum ApprovalState {
    Approved,
    Rejected,
    #[serde(other)]
    Other,
}

impl Run {
    /// The repo it came from, lowercase; empty once that is gone.
    fn head_repo(&self) -> String {
        let from = self.head_repository.as_ref();
        from.map(|repo| repo.full_name.to_lowercase())
            .unwrap_or_default()
    }

    /// How it ended; none while its latest attempt goes on.
    pub(crate) fn ended(&self) -> Option<Conclusion> {
        (self.status == RunStatus::Completed).then(|| self.conclusion.clone())?
    }
}

impl RunStand {
    /// The run that `ended` so, and `waits` for an approval or not, with the `answers` given.
    pub(crate) fn of(
        ended: Option<Conclusion>,
        waits: bool,
        answers: Vec<Approval>,
    ) -> RunStand {
        let (mut approved, mut rejected) = (Vec::new(), Vec::new());
        for Approval { state, user, .. } in answers {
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
            head_repo: run.head_repo(),
            path: run.path,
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
    status: RunStatus,
    conclusion: Option<Conclusion>,
    started_at: Option<Stamp>,
    completed_at: Option<Stamp>,
    run_attempt: u64,
    /// None or 0 until a machine takes it.
    runner_id: Option<u64>,
}

impl From<RunJob> for JobAttempt {
    fn from(job: RunJob) -> Self {
        Self {
            id: job.id,
            name: job.name,
            attempt: job.run_attempt,
            machine: job.runner_id.is_some_and(|runner| runner != 0),
            status: job.status,
            conclusion: job.conclusion,
            started: job.started_at.map(|at| at.0),
            ended: job.completed_at.map(|at| at.0),
        }
    }
}
