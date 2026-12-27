//! Who wrote a request.

use co_core::{
    PullRequestRef,
    Refusal,
};
use co_messages::members::KeptStaff;
use std::collections::BTreeMap;

/// Knows the authors of requests.
pub(crate) trait Authors {
    /// The session of the member who wrote each request that an open task links, read at once.
    fn authors(&self) -> Result<BTreeMap<PullRequestRef, String>, Refusal>;
}

impl Authors for KeptStaff {
    fn authors(&self) -> Result<BTreeMap<PullRequestRef, String>, Refusal> {
        self.read(|index, _| {
            let mut authors = BTreeMap::new();
            for task in index.open() {
                for (name, member) in &task.prs {
                    // The first task that links it names its author.
                    if let Some(pr) = name.pull_request() {
                        let author = || task.member_id(member).to_owned();
                        authors.entry(pr.clone()).or_insert_with(author);
                    }
                }
            }
            authors
        })
    }
}
