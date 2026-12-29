//! What keeps a pull request from merging now.

use crate::{
    MergeState,
    MergeStatus,
    ReviewDecision,
};
use co_core::PullRequestRef;
use std::fmt;

/// What keeps a PR from merging now: the base it would land on, or what GitHub says, by its [`MergeStatus`], a blocked one
/// by its [`ReviewDecision`] first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Blocked {
    /// Stacked on the open PR it names, which merges first: merged now, it would land in that one's branch.
    After(PullRequestRef),
    /// Its base is neither the repo's default branch nor another open PR's.
    OtherBase,
    /// A check failing or running.
    CiRed,
    /// It conflicts with its base.
    Conflicts,
    /// Its base has to be merged in first.
    Behind,
    /// A rule other than a review.
    RequiredCheck,
    /// It is a draft.
    Draft,
    /// An approval is missing.
    NeedsApproval,
    /// A reviewer asks for changes.
    ChangesRequested,
}

impl MergeState {
    /// Each thing that keeps it from merging into the default branch: that it is a draft, then its base, then what else
    /// GitHub says.
    pub fn blocks(&self) -> impl Iterator<Item = Blocked> {
        let base = match &self.stacked_on {
            Some(base) => Some(Blocked::After(base.clone())),
            None => (!self.into_default()).then_some(Blocked::OtherBase),
        };
        let (draft, rest) = match self.button() {
            draft @ Some(Blocked::Draft) => (draft, None),
            rest => (None, rest),
        };
        [draft, base, rest].into_iter().flatten()
    }

    /// What GitHub says blocks its merge button; none where it merges, into whatever branch, and while GitHub works it
    /// out.
    pub fn button(&self) -> Option<Blocked> {
        match (self.status, self.decision) {
            (MergeStatus::Clean | MergeStatus::Unknown, _) => None,
            (MergeStatus::Unstable, _) => Some(Blocked::CiRed),
            (MergeStatus::Dirty, _) => Some(Blocked::Conflicts),
            (MergeStatus::Behind, _) => Some(Blocked::Behind),
            (MergeStatus::Draft, _) => Some(Blocked::Draft),
            (MergeStatus::Blocked, Some(ReviewDecision::ReviewRequired)) => {
                Some(Blocked::NeedsApproval)
            }
            (MergeStatus::Blocked, Some(ReviewDecision::ChangesRequested)) => {
                Some(Blocked::ChangesRequested)
            }
            (MergeStatus::Blocked, Some(ReviewDecision::Approved) | None) => {
                Some(Blocked::RequiredCheck)
            }
        }
    }
}

impl fmt::Display for Blocked {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Blocked::After(base) => write!(f, "after {base}"),
            Blocked::OtherBase => {
                f.write_str("its base is not the repo's default branch")
            }
            Blocked::CiRed => f.write_str("CI red"),
            Blocked::Conflicts => f.write_str("conflicts"),
            Blocked::Behind => f.write_str("behind its base"),
            Blocked::RequiredCheck => f.write_str("a required check"),
            Blocked::Draft => f.write_str("a draft: its author marks it ready"),
            Blocked::NeedsApproval => f.write_str("needs an approval"),
            Blocked::ChangesRequested => f.write_str("changes requested"),
        }
    }
}
