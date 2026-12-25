//! What a request's head files must pass before it merges, where the company checks its own repository's settings.

use co_core::Refusal;

use crate::merge::MergeRequest;

/// The check of a request's head files before its merge.
pub trait HeadFiles {
    /// Refuses `request` where the files at its head fail the check; lets every request into another repository go.
    fn lets(&self, request: &MergeRequest) -> Result<(), Refusal>;
}
