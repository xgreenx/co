//! Who wrote a request.

use co_core::{
    PullRequestRef,
    Refusal,
    TaskId,
};
use co_messages::members::KeptStaff;
use std::collections::BTreeMap;

/// Who wrote a request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Author {
    /// The member's session.
    pub session: String,
    /// The open task that links the request.
    pub task: TaskId,
}

/// Knows the authors of requests.
pub trait Authors {
    /// The member who wrote each request that an open task links, read at once.
    fn authors(&self) -> Result<BTreeMap<PullRequestRef, Author>, Refusal>;
}

impl Authors for KeptStaff {
    fn authors(&self) -> Result<BTreeMap<PullRequestRef, Author>, Refusal> {
        self.read(|index, _| {
            let linked = index.open().flat_map(|task| {
                let id = task.id.parse::<TaskId>().ok();
                let names = task.prs.iter();
                names.filter_map(move |(name, member)| {
                    let author = Author {
                        session: task.member_id(member).to_owned(),
                        task: id.clone()?,
                    };
                    Some((task.shown_by(name)?, author))
                })
            });
            let mut authors = BTreeMap::new();
            for (pr, author) in linked {
                // The first task that links it names its author.
                authors.entry(pr.clone()).or_insert(author);
            }
            authors
        })
    }
}
