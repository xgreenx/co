//! GitHub's words for how a pull request, a review and a head's checks stand.

use std::fmt;

use serde::{
    Deserialize,
    Serialize,
};

/// Whether GitHub merges a PR now: its `mergeStateStatus`, displayed in GitHub's word.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum MergeStatus {
    /// It merges.
    Clean,
    /// It merges, with a check failing or running.
    Unstable,
    /// It conflicts with its base.
    Dirty,
    /// A branch rule asks for its base merged in first.
    Behind,
    /// A branch rule keeps it from merging.
    Blocked,
    /// It is a draft.
    Draft,
    /// GitHub is working it out; every word not listed here reads as this one.
    #[serde(other)]
    Unknown,
}

co_core::named!(MergeStatus, ReviewState);

/// What a base branch's review rules say of a PR: its `reviewDecision`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ReviewDecision {
    /// The rules hold at the head.
    Approved,
    /// A reviewer the rules count asks for changes.
    ChangesRequested,
    /// An approval is missing.
    ReviewRequired,
}

/// What a review says, its `state`, displayed in GitHub's word.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ReviewState {
    /// An approval.
    Approved,
    /// A request for changes.
    ChangesRequested,
    /// Comments alone, a thread reply among them.
    Commented,
    /// An approval or a request for changes someone dismissed.
    Dismissed,
    /// Written and not yet submitted.
    Pending,
}

/// How a head's checks stand together, the `state` of its rollup, displayed in lowercase.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum RollupState {
    /// Every check passed.
    Success,
    /// A check failed.
    Failure,
    /// A commit status reports an error.
    Error,
    /// A check runs.
    Pending,
    /// A required status has not reported.
    Expected,
}

impl fmt::Display for RollupState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Success => "success",
            Self::Failure => "failure",
            Self::Error => "error",
            Self::Pending => "pending",
            Self::Expected => "expected",
        })
    }
}
