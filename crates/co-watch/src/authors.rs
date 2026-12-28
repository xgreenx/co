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
            let linked = index.open().flat_map(|task| {
                let names = task.prs.iter();
                names.filter_map(|(name, member)| {
                    Some((task.shown_by(name)?, task.member_id(member)))
                })
            });
            let mut authors = BTreeMap::new();
            for (pr, author) in linked {
                // The first task that links it names its author.
                authors
                    .entry(pr.clone())
                    .or_insert_with(|| author.to_owned());
            }
            authors
        })
    }
}
