//! News of GitHub, as the webhook's listener or a co command hands it to the daemon.

use crate::hook::{
    Delivery,
    Kind,
};
use co_core::{
    PullRequestRef,
    Repo,
    Sha,
    daemon::Route,
};
use co_github::{
    Base,
    PostId,
    WrittenBy,
};
use serde::{
    Deserialize,
    Serialize,
};
use std::ops::Not;

/// News of GitHub: what the webhook listener keeps from a signed delivery, or what a co command that changed a pull
/// request tells: its kind, the repository, number and commit it names, and of a comment or a review from outside the
/// repository, which one. The daemon reads every fact from GitHub; nothing here is trusted beyond naming what to read.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitHubEvent {
    /// `X-GitHub-Delivery`, for dedupe; none from a co command.
    pub delivery: Option<Delivery>,
    /// `X-GitHub-Event`.
    pub kind: Kind,
    /// The repository.
    pub repo: Repo,
    /// The pull request or issue number, when the event has one.
    pub number: Option<u64>,
    /// The head commit, when the event has one: a push that deleted its branch has none.
    pub head: Option<Sha>,
    /// The comment or review the event is of, when none of the repository's own people wrote it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outside: Option<OutsidePost>,
    /// Whether CI goes on: a suite or a run that has not ended, or a check that has not failed, whose suite's end tells
    /// of it. No checks are read for one.
    #[serde(default, skip_serializing_if = "Not::not")]
    pub going: bool,
    /// What a pull request's own event did to it; none from a co command, whose event has all of it read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub change: Option<PrChange>,
    /// The branch a push moved, none for a tag; or the one that a workflow's run is on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    /// The file of the workflow a run is of, such as `ci.yml`; none for any other event.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workflow: Option<String>,
    /// What the pull request merges into, as each event with the pull request in its body names it: its own, a review's
    /// or an inline comment's; none for any other event.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<Base>,
    /// Whether the pull request is a draft, as the same events as for `base` name it; none for any other event.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub draft: Option<bool>,
}

/// What an event of a pull request did to it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PrChange {
    /// It merged, closed or opened again.
    State,
    /// Its branch was pushed to.
    Pushed,
    /// It is a draft no more.
    Ready,
    /// Its title or its base was changed, it is a draft again, or whether it merges by itself was.
    Edited,
    /// Anything else, such as its text, a label or a review asked for: it stays open at the same head.
    Aside,
}

/// A comment or a review by somebody GitHub does not count among the repository's own people.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OutsidePost {
    /// The comment or the review.
    pub posted: PostId,
    /// Who wrote it.
    pub by: By,
}

/// Who wrote what comes from outside the repository.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum By {
    /// A bot other than our App.
    Bot,
    /// A contributor, by GitHub's number of the account: a member who shows the membership to nobody, or anyone else
    /// with a commit in the repository.
    Contributor(u64),
    /// Anyone else.
    Other,
}

impl By {
    /// Whom `writer` names.
    pub(crate) fn of(writer: &WrittenBy) -> By {
        match writer.contributor() {
            _ if writer.bot() => By::Bot,
            Some(id) => By::Contributor(id),
            None => By::Other,
        }
    }
}

impl GitHubEvent {
    /// The pull request or issue it names; none where it names none.
    pub fn request(&self) -> Option<PullRequestRef> {
        Some(PullRequestRef {
            repo: self.repo.clone(),
            number: self.number?,
        })
    }

    /// Whether it names its pull request at `head`, merging into the branch `base`. An event that names no base tells of none.
    pub(crate) fn finds(&self, head: &Sha, base: &str) -> bool {
        let named = self.base.as_ref();
        self.head.as_ref() == Some(head) && named.is_none_or(|named| named.branch == base)
    }

    /// The same, and whether it is a `draft` there. An event that does not say so counts as one of no draft.
    pub(crate) fn finds_as(&self, head: &Sha, base: &str, draft: bool) -> bool {
        self.finds(head, base) && self.draft.unwrap_or_default() == draft
    }

    /// The news that `pr` merged at `head`, from the command that merged it.
    pub fn merged(pr: &PullRequestRef, head: &Sha) -> GitHubEvent {
        GitHubEvent {
            delivery: None,
            kind: Kind::PullRequest,
            repo: pr.repo.clone(),
            number: Some(pr.number),
            head: Some(head.clone()),
            outside: None,
            going: false,
            change: None,
            branch: None,
            workflow: None,
            base: None,
            draft: None,
        }
    }
}

/// `watch.github`: the webhook listener hands the daemon one checked delivery, or `co pr merge` the merge it made.
pub struct GitHubRoute;

impl Route for GitHubRoute {
    const NAME: &'static str = "watch.github";
    type Ask = GitHubEvent;
    type Answer = ();
}

/// `watch.approved`: a member's approve of a pull request was recorded, which may have been the last it waited for.
pub struct ApprovedRoute;

impl Route for ApprovedRoute {
    const NAME: &'static str = "watch.approved";
    type Ask = PullRequestRef;
    type Answer = ();
}

/// `watch.missed`: the webhook listener had no room or no descriptor for a while, a request's time ran out, or the
/// daemon did not take an event, so GitHub may hold events whose delivery failed.
pub struct MissedRoute;

impl Route for MissedRoute {
    const NAME: &'static str = "watch.missed";
    type Ask = ();
    type Answer = ();
    // A second one says the same.
    const WRITES: bool = false;
}
