//! What wakes the watcher: a file, a folder, a process, GitHub, a deadline or a message, each from its own source.

use crate::hook::{Delivery, Kind};
use co_core::daemon::Route;
use co_core::{MemberName, PullRequestRef, Refusal, Repo, Sha};
use co_github::{PostId, WrittenBy};
use co_messages::envelope::MessageId;
use serde::{Deserialize, Serialize};
use std::ops::Not;
use std::path::PathBuf;
use std::sync::mpsc::Sender;

/// One thing the watcher reacts to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WatchEvent {
    /// A followed file grew; read it from its kept place.
    Grew {
        /// The file.
        path: PathBuf,
    },
    /// A followed file was deleted, renamed or revoked; reopen it by path.
    Replaced {
        /// The file.
        path: PathBuf,
    },
    /// A followed folder's entries changed; read its listing.
    Listed {
        /// The folder.
        dir: PathBuf,
    },
    /// A followed process exited.
    Exited {
        /// Its pid.
        pid: i32,
    },
    /// GitHub announced a change.
    GitHub(GitHubEvent),
    /// A deadline came.
    Due(Deadline),
    /// The daemon logged a message.
    Message(MessageId),
}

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
    /// The head commit, when the event has one.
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
    /// The branch a push moved; none for a tag.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
}

/// What an event of a pull request did to it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PrChange {
    /// It merged, closed or opened again.
    State,
    /// Its branch was pushed to.
    Pushed,
    /// Anything else, such as a title, a label or a review asked for: it stays open at the same head.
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
        }
    }
}

/// A deadline the watcher keeps: what nothing announces.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Deadline {
    /// A member's riding notices reach the ride cap.
    Ride(MemberName),
    /// A backed-off read is due again.
    Backoff(String),
    /// The disk check is due.
    Disk,
    /// The tasks branch has gone unpublished past its limit.
    Unpublished,
}

/// One source of watch events: it arms its watches, then sends each event to the watcher's channel until it fails.
pub trait Source: Send {
    /// Runs until the channel closes or the source fails.
    fn run(self: Box<Self>, events: Sender<WatchEvent>) -> Result<(), Refusal>;
}

/// `watch.github`: the webhook listener hands the daemon one checked delivery, or `co pr merge` the merge it made.
pub struct GitHubRoute;

impl Route for GitHubRoute {
    const NAME: &'static str = "watch.github";
    type Ask = GitHubEvent;
    type Answer = ();
}

/// `watch.missed`: the webhook listener had no room for a while, a request's time ran out, or the daemon did not take
/// an event, so GitHub may hold events whose delivery failed.
pub struct MissedRoute;

impl Route for MissedRoute {
    const NAME: &'static str = "watch.missed";
    type Ask = ();
    type Answer = ();
    // A second one says the same.
    const WRITES: bool = false;
}
