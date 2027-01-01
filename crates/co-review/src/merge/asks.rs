//! What a request's merge asks of the company beside itself: whoever merges answers it in the same call.

use co_core::Refusal;

use crate::merge::MergeRequest;

/// What asks something of the company at a merge, and keeps the answer.
pub trait Asks {
    /// What `request`'s merge asks, with its answer; none where it asks nothing. Refused, with what it asks, while nobody
    /// answers.
    fn lets(&self, request: &MergeRequest) -> Result<Option<Asked>, Refusal>;

    /// Keeps the answer to `asked`, before the merge starts: how a merge ended is not always known.
    fn keeps(&self, asked: &Asked) -> Result<(), Refusal>;
}

/// What a merge asks of the company, answered before the merge.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Asked {
    /// By what the answer to each thing it asks is kept.
    pub keys: Vec<String>,
    /// The answer.
    pub done: String,
}
