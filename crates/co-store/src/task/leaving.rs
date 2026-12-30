//! Which conversation a row was left for as it was taken.

use co_core::Body;

use super::Task;
use crate::{
    Row,
    roster::Running,
};

impl Task {
    /// Whether `row` begins in another conversation than the one that its taker's chat is `running`, by its last take, or by that
    /// of the row which it was taken with. A take from before the conversation began tells of an earlier one, which may have had
    /// the same name.
    pub fn leaves_for(&self, row: &str, running: &Running) -> bool {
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
            // The rows of a piece whose first one was let go begin with nothing.
            *first != row && self.row_takes.contains_key(*first)
        });
        leaves(own) || first.and_then(last).is_some_and(leaves)
    }
}
