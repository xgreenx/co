//! Which conversation a row was left for as it was taken, and which rows go on in one.

use std::collections::{
    BTreeMap,
    BTreeSet,
};

use co_core::Body;

use super::Task;
use crate::{
    Plan,
    Row,
    roster::Running,
};

impl Task {
    /// The rows that go on in one conversation with `row`, itself among them: by its last take, it was taken with them, or joined
    /// one of them. None where nobody took it.
    pub fn piece_of(&self, row: &str) -> BTreeSet<&str> {
        let mut firsts: BTreeMap<&str, &str> = BTreeMap::new();
        for event in &self.events {
            let Body::Taken(taken) = &event.body else {
                continue;
            };
            let own = Row::id_of(&taken.row);
            let first = taken.said.joins.as_deref().unwrap_or(own);
            let first = match first == own {
                true => own,
                false => firsts.get(first).copied().unwrap_or(first),
            };
            firsts.insert(own, first);
        }
        let Some(first) = firsts.get(row) else {
            return BTreeSet::new();
        };
        let same = firsts.iter().filter(|(_, one)| *one == first);
        same.map(|(row, _)| *row).chain([*first]).collect()
    }

    /// Whether `row` begins in another conversation than the one that its taker's chat is `running`, by its last take, or by that
    /// of the row which it was taken with. A take from before the conversation began tells of an earlier one, which may have had
    /// the same name. `plan` is the task's, which tells whether that row is still ahead.
    pub fn leaves_for(&self, plan: &Plan, row: &str, running: &Running) -> bool {
        let last = |row: &str| {
            let events = self.events.iter().rev();
            let mut since = events.take_while(|event| event.at > running.since);
            since.find_map(|event| match &event.body {
                Body::Taken(taken) if Row::id_of(&taken.row) == row => {
                    Some((taken.leaves.as_deref(), &taken.said.joins))
                }
                Body::WentBack(back) if back.row == row => {
                    Some((Some(back.leaves.as_str()), &None))
                }
                _ => None,
            })
        };
        let leaves = |(left, _): (Option<&str>, &Option<String>)| {
            left == Some(&running.conversation)
        };
        let Some(own) = last(row) else {
            return false;
        };
        let first = own.1.as_deref().filter(|first| {
            // The rows of a piece whose first one was let go, or is over, begin with nothing.
            let ahead = |first: Row| self.take_of(&first).is_some();
            *first != row && plan.open_row(first).is_some_and(ahead)
        });
        leaves(own) || first.and_then(last).is_some_and(leaves)
    }
}
