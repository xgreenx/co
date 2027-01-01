//! A signed delivery's body, read only for the repository, the number and the head commit its kind names. Every
//! other field is skipped unread, but for who wrote a comment or a review, the branch a push went to, what a pull
//! request merges into, whether it is a draft and the file of a run's workflow, so no title, body or login leaves the listener.

use crate::{
    event::{
        By,
        GitHubEvent,
        OutsidePost,
        PrChange,
    },
    hook::delivery::{
        Delivery,
        Kind,
    },
};
use co_core::{
    Repo,
    Sha,
};
use co_github::{
    Base,
    Conclusion,
    PostId,
    WrittenBy,
};
use serde::{
    Deserialize,
    de::IgnoredAny,
};

/// The fields of a delivery's JSON body the listener reads.
#[derive(Deserialize)]
pub(crate) struct Payload {
    action: Option<Action>,
    repository: Option<Repository>,
    pull_request: Option<PullRequest>,
    issue: Option<Numbered>,
    comment: Option<Wrote>,
    review: Option<Wrote>,
    check_suite: Option<Suite>,
    check_run: Option<Suite>,
    workflow_run: Option<Suite>,
    /// What an edit of a pull request changed.
    #[serde(default)]
    changes: Changes,
    /// A push's new head; forty zeros where it deleted its branch.
    after: Option<Sha>,
    /// The ref a push moved.
    #[serde(rename = "ref")]
    moved: Option<String>,
}

/// Which of a pull request's fields an edit changed.
#[derive(Default, Deserialize)]
struct Changes {
    title: Option<IgnoredAny>,
    base: Option<IgnoredAny>,
}

/// What happened to what a delivery is of.
#[derive(Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Action {
    /// A suite, a check or a run ended.
    Completed,
    /// A pull request merged or closed.
    Closed,
    /// A closed pull request opened again.
    Reopened,
    /// A pull request's branch was pushed to.
    Synchronize,
    /// A draft was made ready.
    ReadyForReview,
    /// A pull request was made a draft again.
    ConvertedToDraft,
    /// A pull request was set to merge by itself.
    AutoMergeEnabled,
    /// It was set to do so no more.
    AutoMergeDisabled,
    /// Any other, such as `created`.
    #[serde(other)]
    Other,
}

impl From<Action> for PrChange {
    fn from(action: Action) -> PrChange {
        match action {
            Action::Closed | Action::Reopened => PrChange::State,
            Action::Synchronize => PrChange::Pushed,
            Action::ReadyForReview => PrChange::Ready,
            Action::ConvertedToDraft
            | Action::AutoMergeEnabled
            | Action::AutoMergeDisabled => PrChange::Edited,
            Action::Completed | Action::Other => PrChange::Aside,
        }
    }
}

#[derive(Deserialize)]
struct Repository {
    full_name: Repo,
    #[serde(default)]
    private: bool,
}

/// A comment or a review: GitHub's number for it and who wrote it.
#[derive(Deserialize)]
struct Wrote {
    id: u64,
    #[serde(flatten)]
    writer: WrittenBy,
}

impl Wrote {
    /// What it is to the daemon as `posted` on a repository, unless one of the repository's own people wrote it.
    fn outside(&self, posted: impl FnOnce(u64) -> PostId) -> Option<OutsidePost> {
        (!self.writer.inside()).then(|| OutsidePost {
            posted: posted(self.id),
            by: By::of(&self.writer),
        })
    }
}

#[derive(Deserialize)]
struct PullRequest {
    number: u64,
    head: Commit,
    base: Option<MergesInto>,
    draft: Option<bool>,
}

/// The branch a pull request merges into, and the commit GitHub compares it with.
#[derive(Deserialize)]
struct MergesInto {
    #[serde(rename = "ref")]
    branch: String,
    sha: Sha,
}

impl From<MergesInto> for Base {
    fn from(into: MergesInto) -> Base {
        Base {
            branch: into.branch,
            tip: into.sha,
        }
    }
}

#[derive(Deserialize)]
struct Commit {
    sha: Sha,
}

#[derive(Deserialize)]
struct Numbered {
    number: u64,
}

/// A check suite, a check run or a workflow run: the commit it ran on, the pull requests of the same repository whose
/// head that commit is, and how it ended.
#[derive(Deserialize)]
struct Suite {
    head_sha: Sha,
    #[serde(default)]
    pull_requests: Vec<Numbered>,
    /// How it ended; none before.
    conclusion: Option<Conclusion>,
    /// The workflow's file in the repository; a run's alone.
    path: Option<String>,
    /// The branch it ran on; a run's alone.
    head_branch: Option<String>,
}

impl Suite {
    /// The run's commit, and its pull request's number when exactly one names it.
    fn named(self) -> (Option<u64>, Option<Sha>) {
        let number = match self.pull_requests.as_slice() {
            [one] => Some(one.number),
            _ => None,
        };
        (number, Some(self.head_sha))
    }

    /// The name of its workflow's file, without the branch GitHub may write behind it, as in `ci.yml@a/b`.
    fn file(&self) -> Option<String> {
        let path = self.path.as_deref()?.split('@').next()?;
        let name = path.rsplit('/').next()?;
        Some(name.to_owned())
    }

    /// Whether it ended and failed.
    fn failed(&self) -> bool {
        self.conclusion.as_ref().is_some_and(Conclusion::failed)
    }
}

impl Payload {
    /// The event this delivery names for the daemon, or none when the body lacks the repository or the object its
    /// kind carries.
    pub(crate) fn event(mut self, delivery: Delivery, kind: Kind) -> Option<GitHubEvent> {
        let Repository {
            full_name: repo,
            private,
        } = self.repository?;
        // Only its own people reach a private repository.
        let outside = match kind {
            _ if private => None,
            Kind::IssueComment => self.comment?.outside(PostId::Comment),
            Kind::PullRequestReviewComment => self.comment?.outside(PostId::Inline),
            Kind::PullRequestReview => self.review?.outside(PostId::Review),
            _ => None,
        };
        let ended = self.action == Some(Action::Completed);
        let edited = self.changes.title.is_some() || self.changes.base.is_some();
        let going = match kind {
            Kind::CheckSuite | Kind::WorkflowRun => !ended,
            Kind::CheckRun => {
                !(ended && self.check_run.as_ref().is_some_and(Suite::failed))
            }
            _ => false,
        };
        let change = self
            .action
            .filter(|_| kind == Kind::PullRequest)
            .map(PrChange::from)
            .map(|change| match change {
                PrChange::Aside if edited => PrChange::Edited,
                change => change,
            });
        let branch = match kind {
            Kind::Push => self
                .moved
                .and_then(|moved| moved.strip_prefix("refs/heads/").map(str::to_owned)),
            Kind::WorkflowRun => self
                .workflow_run
                .as_mut()
                .and_then(|run| run.head_branch.take()),
            _ => None,
        };
        let workflow = self.workflow_run.as_ref().and_then(Suite::file);
        let base = self
            .pull_request
            .as_mut()
            .and_then(|pr| pr.base.take())
            .map(Base::from);
        let draft = self.pull_request.as_ref().and_then(|pr| pr.draft);
        let (number, head) = match kind {
            Kind::PullRequest
            | Kind::PullRequestReview
            | Kind::PullRequestReviewComment => self
                .pull_request
                .map(|pr| (Some(pr.number), Some(pr.head.sha)))?,
            Kind::IssueComment | Kind::Issues => {
                self.issue.map(|issue| (Some(issue.number), None))?
            }
            Kind::CheckSuite => self.check_suite.map(Suite::named)?,
            Kind::CheckRun => self.check_run.map(Suite::named)?,
            Kind::WorkflowRun => self.workflow_run.map(Suite::named)?,
            Kind::Push => {
                let after = self.after?;
                let is_deleted = after.as_str().bytes().all(|digit| digit == b'0');
                (None, (!is_deleted).then_some(after))
            }
        };
        Some(GitHubEvent {
            delivery: Some(delivery),
            kind,
            repo,
            number,
            head,
            outside,
            going,
            change,
            branch,
            workflow,
            base,
            draft,
        })
    }
}
