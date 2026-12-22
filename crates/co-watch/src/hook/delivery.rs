//! What a GitHub delivery names, each parsed into its type: the event's kind, the delivery's id and a commit.

use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;

/// The events the GitHub App sends the listener, each by its `X-GitHub-Event` name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub enum Kind {
    /// `pull_request`: opened, pushed, closed or merged, retargeted.
    PullRequest,
    /// `pull_request_review`: a review submitted, edited or dismissed.
    PullRequestReview,
    /// `pull_request_review_comment`: a comment on a pull request's diff.
    PullRequestReviewComment,
    /// `issue_comment`: a comment on an issue or a pull request.
    IssueComment,
    /// `issues`: an issue opened, edited or closed.
    Issues,
    /// `check_suite`: a commit's checks requested or completed.
    CheckSuite,
    /// `check_run`: one check created or completed.
    CheckRun,
    /// `workflow_run`: an Actions run requested, in progress or completed.
    WorkflowRun,
    /// `push`: a branch or tag moved.
    Push,
}

/// Each kind beside its `X-GitHub-Event` name.
const KINDS: [(Kind, &str); 9] = [
    (Kind::PullRequest, "pull_request"),
    (Kind::PullRequestReview, "pull_request_review"),
    (Kind::PullRequestReviewComment, "pull_request_review_comment"),
    (Kind::IssueComment, "issue_comment"),
    (Kind::Issues, "issues"),
    (Kind::CheckSuite, "check_suite"),
    (Kind::CheckRun, "check_run"),
    (Kind::WorkflowRun, "workflow_run"),
    (Kind::Push, "push"),
];

/// An `X-GitHub-Event` name the listener hands on to no one: `ping`, or an event the App was not set to send.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("an event of no watched kind")]
pub struct Unwatched;

impl FromStr for Kind {
    type Err = Unwatched;

    fn from_str(name: &str) -> Result<Kind, Unwatched> {
        KINDS
            .iter()
            .find(|(_, known)| *known == name)
            .map(|(kind, _)| *kind)
            .ok_or(Unwatched)
    }
}

impl fmt::Display for Kind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = KINDS.iter().find(|(kind, _)| kind == self).map_or("", |(_, name)| name);
        f.write_str(name)
    }
}

impl TryFrom<String> for Kind {
    type Error = Unwatched;

    fn try_from(name: String) -> Result<Kind, Unwatched> {
        name.parse()
    }
}

impl From<Kind> for String {
    fn from(kind: Kind) -> String {
        kind.to_string()
    }
}

/// The longest delivery id kept; GitHub's are 36-character GUIDs.
const DELIVERY_MAX: usize = 64;

/// `X-GitHub-Delivery`: the id GitHub gives one delivery, and keeps on its redelivery.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Delivery(String);

/// A delivery id that is not a GUID's hex digits and dashes.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("not a delivery id: up to {DELIVERY_MAX} hex digits and dashes")]
pub struct NotADelivery;

impl FromStr for Delivery {
    type Err = NotADelivery;

    fn from_str(id: &str) -> Result<Delivery, NotADelivery> {
        let guid = |c: char| c.is_ascii_hexdigit() || c == '-';
        if (1..=DELIVERY_MAX).contains(&id.len()) && id.chars().all(guid) {
            Ok(Delivery(id.to_owned()))
        } else {
            Err(NotADelivery)
        }
    }
}

impl fmt::Display for Delivery {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl TryFrom<String> for Delivery {
    type Error = NotADelivery;

    fn try_from(id: String) -> Result<Delivery, NotADelivery> {
        id.parse()
    }
}

impl From<Delivery> for String {
    fn from(delivery: Delivery) -> String {
        delivery.0
    }
}

/// A commit's full sha: 40 hex digits, lowercase.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Sha(String);

/// A text that is not 40 hex digits.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("not a commit sha: 40 hex digits")]
pub struct NotASha;

impl FromStr for Sha {
    type Err = NotASha;

    fn from_str(sha: &str) -> Result<Sha, NotASha> {
        if sha.len() == 40 && sha.chars().all(|c| c.is_ascii_hexdigit()) {
            Ok(Sha(sha.to_ascii_lowercase()))
        } else {
            Err(NotASha)
        }
    }
}

impl fmt::Display for Sha {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl TryFrom<String> for Sha {
    type Error = NotASha;

    fn try_from(sha: String) -> Result<Sha, NotASha> {
        sha.parse()
    }
}

impl From<Sha> for String {
    fn from(sha: Sha) -> String {
        sha.0
    }
}
