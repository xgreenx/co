//! Who gave a verdict on which task, and when: a turn in which its member gave one was a review of that task.

use std::collections::HashMap;

use co_store::{
    store::ReadStore,
    task::Tasks as _,
};
use jiff::Timestamp;

use crate::ledger::Member;

/// A verdict, as the store keeps it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reviewed {
    /// The task it was given on.
    pub task: String,
    /// The session that gave it.
    pub session: String,
    /// When.
    pub at: Timestamp,
}

/// Who tells the verdicts.
pub trait Verdicts: Send + Sync {
    /// Every one given.
    fn given(&self) -> Vec<Reviewed>;
}

impl Verdicts for ReadStore {
    /// None, with a warning, while the store does not read.
    fn given(&self) -> Vec<Reviewed> {
        let tasks = match self.tasks() {
            Ok(listing) => listing.tasks,
            Err(error) => {
                tracing::warn!(%error, "co usage: the verdicts do not read, so no turn counts as a review for one");
                return Vec::new();
            }
        };
        let given = tasks.iter().flat_map(|task| {
            task.verdicts().map(|given| Reviewed {
                task: task.id.clone(),
                session: given.session.to_owned(),
                at: given.at.into(),
            })
        });
        given.collect()
    }
}

/// The verdicts by the session that gave them, each session's in the order of their times.
#[derive(Debug, Default)]
pub(crate) struct Reviews(HashMap<String, Vec<(Timestamp, String)>>);

impl From<Vec<Reviewed>> for Reviews {
    fn from(given: Vec<Reviewed>) -> Reviews {
        let mut reviews: HashMap<String, Vec<(Timestamp, String)>> = HashMap::new();
        for Reviewed { task, session, at } in given {
            reviews.entry(session).or_default().push((at, task));
        }
        for given in reviews.values_mut() {
            given.sort_unstable();
        }
        Reviews(reviews)
    }
}

impl Reviews {
    /// The tasks `member` gave a verdict on from `start` to `end`; none for a stretch without both times.
    pub(crate) fn within(
        &self,
        member: &Member,
        start: Option<Timestamp>,
        end: Option<Timestamp>,
    ) -> Vec<&str> {
        let (Some(start), Some(end)) = (start, end) else {
            return Vec::new();
        };
        let given = member.keys.iter().filter_map(|key| self.0.get(key));
        let within = given.flat_map(|given| {
            let first = given.partition_point(|(at, _)| *at < start);
            given[first..].iter().take_while(move |(at, _)| *at <= end)
        });
        within.map(|(_, task)| task.as_str()).collect()
    }
}
