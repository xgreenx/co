//! The holds members set on pull requests, as the judge of a merge asks for them.

use co_core::{PullRequestRef, Refusal};
use co_messages::queue::HeldPr;

/// Who tells the holds that stand.
pub trait Holds {
    /// The holds on `pr`. An error where nobody tells them, and then nothing merges.
    fn on(&self, pr: &PullRequestRef) -> Result<Vec<HeldPr>, Refusal>;
}

/// The holds of a company that judges no merge: it tells none, so nothing merges through it.
#[derive(Clone, Copy, Debug)]
pub struct Untold;

impl Holds for Untold {
    fn on(&self, pr: &PullRequestRef) -> Result<Vec<HeldPr>, Refusal> {
        Err(Refusal::new(format!("whether {pr} is held is not known here.")))
    }
}
