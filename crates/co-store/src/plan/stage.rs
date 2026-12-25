//! How far a plan row is, and what has to happen next: worked out from how the row stands and from its requests.

use std::fmt;

use co_core::{At, Group, PullRequestRef};
use co_github::Checks;
use serde::{Deserialize, Serialize};

use super::RowState;
use crate::task::Turn;

/// How far a row is, from what stands still to what is almost done.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    /// A person holds it.
    Stopped,
    /// It cannot begin until something else has come.
    Waiting,
    /// Nobody began it.
    NotStarted,
    /// Its member works on it.
    Working,
    /// A request of it lacks an approve or the end of its checks.
    InReview,
    /// Its requests are approved, and their checks passed.
    ReadyToMerge,
    /// Its requests merged, and the program that serves lacks one of them.
    Merged,
    /// All that merged of it serves, and its member has not ended it yet.
    Live,
}

impl Stage {
    /// Each of them, in their order.
    pub const ALL: [Stage; 8] = [
        Stage::Stopped,
        Stage::Waiting,
        Stage::NotStarted,
        Stage::Working,
        Stage::InReview,
        Stage::ReadyToMerge,
        Stage::Merged,
        Stage::Live,
    ];
}

impl fmt::Display for Stage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Stage::Stopped => "stopped",
            Stage::Waiting => "waiting",
            Stage::NotStarted => "not started",
            Stage::Working => "working",
            Stage::InReview => "in review",
            Stage::ReadyToMerge => "ready to merge",
            Stage::Merged => "merged, waits for a version",
            Stage::Live => "live, last look",
        })
    }
}

/// A request linked to a row, neither closed nor taken off it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RowRequest {
    /// Its link.
    pub pr: PullRequestRef,
    /// How it stands.
    pub stands: Requested,
}

/// How a row's request stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Requested {
    /// It is open and its author still writes it.
    Draft,
    /// It is open for its reviewers.
    Open {
        /// How the checks at its head stand.
        checks: Checks,
        /// What its approves lack.
        lacks: Lacks,
    },
    /// It merged.
    Merged {
        /// Whether what serves holds it: false for a program's change that no serving version has yet.
        serves: bool,
    },
}

/// What a request's approves lack at its head.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Lacks {
    /// Nothing.
    Nothing,
    /// A reviewer asks for changes there.
    Changes,
    /// An approve by each of these groups; by any reviewer, where nobody can say which ones it needs.
    Approves(Vec<Group>),
}

/// What has to happen next for a row to go on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Next {
    /// Whoever stopped it lets it go; it stood at this stage, where its requests or its plan say one.
    Lift(Option<Stage>),
    /// What it waits for comes, in words.
    Come(String),
    /// Somebody begins it, in words.
    Begin(String),
    /// Its member opens a request.
    Write,
    /// Its member makes a draft ready.
    Finish,
    /// Its member mends a check that failed.
    Mend,
    /// Its member answers the changes a reviewer asks for.
    Answer,
    /// These groups approve; any reviewer, where none is named.
    Approve(Vec<Group>),
    /// The checks end.
    Check,
    /// It is merged.
    Merge,
    /// A version that holds it serves.
    Serve,
    /// Its member looks at it live and ends it, or goes on with its next part.
    Look,
}

/// Where a row stands: what comes next, and how many of its requests merged.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stood {
    /// What comes next, which says the stage.
    pub next: Next,
    /// How many of its requests merged.
    pub merged: usize,
    /// How many requests it has.
    pub requests: usize,
    /// When something of it last changed; none before anything did.
    pub moved: Option<At>,
}

impl Next {
    /// What comes next for an open row in `state` with these requests.
    pub fn of(state: &RowState<'_>, requests: &[RowRequest]) -> Next {
        match state {
            RowState::Held(_) => Next::Lift(Next::by_requests(requests).map(|next| next.stage())),
            RowState::Waits { wait, .. } => Next::Come(wait.to_string()),
            RowState::Ready(_) => Next::by_requests(requests).unwrap_or_else(|| Next::Begin(state.to_string())),
            RowState::Taken(_) | RowState::InReview { .. } | RowState::Done | RowState::Dropped => {
                Next::by_requests(requests).unwrap_or(Next::Write)
            }
        }
    }

    /// This, for a row that the owner's stop holds: one that waits goes on waiting.
    #[must_use]
    pub fn stopped(self) -> Next {
        match self.stage() {
            Stage::Stopped | Stage::Waiting => self,
            stage => Next::Lift(Some(stage)),
        }
    }

    /// What `requests` need next, the one furthest behind first; none without any.
    fn by_requests(requests: &[RowRequest]) -> Option<Next> {
        requests
            .iter()
            .map(|one| Next::from(&one.stands))
            .min_by_key(Next::rank)
    }

    /// The order in which a row's requests say what comes next.
    fn rank(&self) -> u8 {
        match self {
            Next::Mend => 0,
            Next::Answer => 1,
            Next::Approve(_) => 2,
            Next::Check => 3,
            Next::Merge => 4,
            Next::Finish => 5,
            Next::Serve => 6,
            Next::Look => 7,
            Next::Lift(_) | Next::Come(_) | Next::Begin(_) | Next::Write => 8,
        }
    }

    /// The stage of a row that needs this next.
    pub fn stage(&self) -> Stage {
        match self {
            Next::Lift(_) => Stage::Stopped,
            Next::Come(_) => Stage::Waiting,
            Next::Begin(_) => Stage::NotStarted,
            Next::Write | Next::Finish | Next::Mend => Stage::Working,
            Next::Answer | Next::Approve(_) | Next::Check => Stage::InReview,
            Next::Merge => Stage::ReadyToMerge,
            Next::Serve => Stage::Merged,
            Next::Look => Stage::Live,
        }
    }
}

impl From<&Requested> for Next {
    fn from(stands: &Requested) -> Next {
        match stands {
            Requested::Draft => Next::Finish,
            Requested::Open {
                checks: Checks::Failing,
                ..
            } => Next::Mend,
            Requested::Open {
                lacks: Lacks::Changes, ..
            } => Next::Answer,
            Requested::Open {
                lacks: Lacks::Approves(groups),
                ..
            } => Next::Approve(groups.clone()),
            Requested::Open {
                checks: Checks::Pending,
                ..
            } => Next::Check,
            Requested::Open { .. } => Next::Merge,
            Requested::Merged { serves: false } => Next::Serve,
            Requested::Merged { serves: true } => Next::Look,
        }
    }
}

impl fmt::Display for Next {
    /// What comes next and who does it.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Next::Lift(Some(stage)) => write!(f, "whoever stopped it lets it go; it stood at: {stage}"),
            Next::Lift(None) => f.write_str("whoever stopped it lets it go"),
            Next::Come(wait) => f.write_str(wait),
            Next::Begin(ready) => f.write_str(ready),
            Next::Write => f.write_str("its member opens a request"),
            Next::Finish => f.write_str("its member makes the draft ready"),
            Next::Mend => f.write_str("its member mends a failed check"),
            Next::Answer => f.write_str("its member answers the changes asked for"),
            Next::Approve(groups) if groups.is_empty() => f.write_str("a reviewer approves its newest version"),
            Next::Approve(groups) => write!(f, "approves by {}", Turn::positions(groups)),
            Next::Check => f.write_str("approved, its checks still run"),
            Next::Merge => f.write_str("approved, the merge"),
            Next::Serve => f.write_str("a version of co that holds it"),
            Next::Look => f.write_str("its member looks at it live and ends it, or goes on with its next part"),
        }
    }
}

impl Stood {
    /// Where an open row in `state` stands with these requests, which last changed at `moved`.
    pub fn of(state: &RowState<'_>, requests: &[RowRequest], moved: Option<At>) -> Stood {
        let merged = requests
            .iter()
            .filter(|one| matches!(one.stands, Requested::Merged { .. }));
        Stood {
            next: Next::of(state, requests),
            merged: merged.count(),
            requests: requests.len(),
            moved,
        }
    }
}
