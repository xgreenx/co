//! The holds members set on pull requests, as the judge of a merge asks for them.

use std::fmt;

use co_core::{PullRequestRef, Refusal};
use co_messages::queue::HeldPr;

/// Who tells the holds that stand.
pub trait Holds {
    /// The holds on `pr`. An error where nobody tells them, and then nothing merges.
    fn on(&self, pr: &PullRequestRef) -> Result<Vec<HeldPr>, Refusal>;

    /// Whether a hold may stand on any pull request: no is sure, yes is not.
    fn may_be(&self) -> bool {
        true
    }
}

/// The holds of a company that judges no merge: it tells none, so nothing merges through it.
#[derive(Clone, Copy, Debug)]
pub struct Untold;

impl Holds for Untold {
    fn on(&self, pr: &PullRequestRef) -> Result<Vec<HeldPr>, Refusal> {
        Err(Refusal::new(format!("whether {pr} is held is not known here.")))
    }
}

/// A hold as whoever merges, or asks where a PR stands, reads it, with who ends it.
pub(crate) struct Held<'h>(pub(crate) &'h HeldPr);

impl fmt::Display for Held<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Held(hold) = self;
        let HeldPr { pr, by, .. } = hold;
        write!(f, "{hold} ({by} or the manager ends it: co pr unhold {pr})")
    }
}
