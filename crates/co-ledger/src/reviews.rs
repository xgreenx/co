//! How the reviews stand that an open request needs, as whoever calls the reviewers knows it.

use std::collections::BTreeMap;

use co_core::{
    At,
    Decision,
    Group,
    PullRequestRef,
};

/// A review that a request needs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NeededReview {
    /// The positions that fill it.
    pub group: Group,
    /// How it stands.
    pub stands: ReviewStands,
}

/// How a review that a request needs stands. Each member is named by the session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReviewStands {
    /// It is in, and counts at the newest commit.
    Given {
        /// Who gave it.
        by: String,
        /// What it says.
        decision: Decision,
        /// When.
        at: At,
    },
    /// Somebody reads.
    Read {
        /// Who.
        by: String,
        /// Since when.
        since: At,
    },
    /// It is open to its role.
    Free {
        /// Since when.
        since: At,
    },
    /// The work on it is stopped, and nobody is called meanwhile.
    Stopped,
    /// It waits for the answer about the design.
    WaitsForDesign,
    /// Nobody can take it.
    NobodyCan,
}

/// Who tells how the reviews of the requests stand.
pub trait TellsReviews: Send + Sync {
    /// The reviews of each request whose reviewers are called.
    fn reviews(&self) -> BTreeMap<PullRequestRef, Vec<NeededReview>>;
}
