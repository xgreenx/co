//! Who wrote a request.

use co_core::{
    PullRequestRef,
    Refusal,
};
use co_messages::members::KeptStaff;

/// Knows the author of a request.
pub(crate) trait Authors {
    /// The session of the member who wrote `pr`; none where no open task links it.
    fn author(&self, pr: &PullRequestRef) -> Result<Option<String>, Refusal>;
}

impl Authors for KeptStaff {
    fn author(&self, pr: &PullRequestRef) -> Result<Option<String>, Refusal> {
        self.read(|index, _| {
            let task = index.open().find(|task| task.prs.contains_key(pr))?;
            Some(task.member_id(task.prs.get(pr)?).to_owned())
        })
    }
}
