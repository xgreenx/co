//! Who wrote a request or a change.

use co_core::{
    ChangeName,
    Refusal,
    TaskId,
};
use co_messages::members::KeptStaff;
use std::collections::BTreeMap;

/// Who wrote it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Author {
    /// The member's session.
    pub session: String,
    /// The open task that holds it.
    pub task: TaskId,
}

/// Knows the authors of requests and changes.
pub trait Authors {
    /// The member who wrote each request that an open task links and each change that one holds, read at once. A change that
    /// a pull request shows goes by its link.
    fn authors(&self) -> Result<BTreeMap<ChangeName, Author>, Refusal>;
}

impl Authors for KeptStaff {
    fn authors(&self) -> Result<BTreeMap<ChangeName, Author>, Refusal> {
        self.read(|index, _| {
            let linked = index.open().flat_map(|task| {
                let id = task.id.parse::<TaskId>().ok();
                let names = task.prs.iter();
                names.filter_map(move |(name, member)| {
                    let author = Author {
                        session: task.member_id(member).to_owned(),
                        task: id.clone()?,
                    };
                    let link = task.shown_by(name).cloned();
                    Some((link.map_or_else(|| name.clone(), ChangeName::from), author))
                })
            });
            let mut authors = BTreeMap::new();
            for (name, author) in linked {
                // The first task that holds it names its author.
                authors.entry(name).or_insert(author);
            }
            authors
        })
    }
}
