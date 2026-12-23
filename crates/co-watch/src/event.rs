//! What wakes the watcher: a file, a folder, a process, GitHub, a deadline or a message, each from its own source.

use crate::hook::{Delivery, Kind};
use co_core::daemon::Route;
use co_core::{MemberName, Refusal, Repo, Sha};
use co_messages::envelope::MessageId;
use serde::{Deserialize, Serialize};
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

/// What the webhook listener keeps from a signed delivery: its id, its kind, and the repository, number and commit it
/// names. The daemon reads every fact from GitHub; nothing here is trusted beyond naming what to read.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitHubEvent {
    /// `X-GitHub-Delivery`, for dedupe.
    pub delivery: Delivery,
    /// `X-GitHub-Event`.
    pub kind: Kind,
    /// The repository.
    pub repo: Repo,
    /// The pull request or issue number, when the event has one.
    pub number: Option<u64>,
    /// The head commit, when the event has one.
    pub head: Option<Sha>,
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

/// `watch.github`: the webhook listener hands the daemon one checked delivery.
pub struct GitHubRoute;

impl Route for GitHubRoute {
    const NAME: &'static str = "watch.github";
    type Ask = GitHubEvent;
    type Answer = ();
}
