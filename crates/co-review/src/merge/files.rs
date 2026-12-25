//! What the files a request's merge makes must pass before it merges, where the company checks its own repository's
//! settings.

use co_core::Refusal;

use crate::merge::MergeRequest;

/// The check of the files a request's merge makes, before it merges.
pub trait HeadFiles {
    /// Refuses `request` where the files its merge makes fail the check, else what the check tells of them; lets every
    /// request into another repository go.
    fn lets(&self, request: &MergeRequest) -> Result<Option<String>, Refusal>;
}
