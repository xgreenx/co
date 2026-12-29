//! What a request's merge asks of the company beside itself: whoever merges answers it in the same call.

use co_core::{
    Refusal,
    Sha,
};

use crate::merge::MergeRequest;

/// What asks something of the company at a merge, and keeps the answer.
pub trait Asks {
    /// What `request`'s merge asks, with its answer; none where it asks nothing. Refused, with what it asks, while nobody
    /// answers.
    fn lets(&self, request: &MergeRequest) -> Result<Option<Asked>, Refusal>;

    /// Keeps the answer to `asked` once `request` merged, and says so, or why it is not kept.
    fn keeps(&self, request: &MergeRequest, asked: &Asked) -> String;
}

/// What a merge asks of the company, answered before the merge.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Asked {
    /// Main as it stood before the merge.
    pub main: Sha,
    /// The files the merge adds that ask it, by their paths.
    pub files: Vec<String>,
    /// The answer.
    pub done: String,
}
