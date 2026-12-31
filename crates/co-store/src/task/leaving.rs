//! Which conversation a row was left for as it was taken, and which rows go on in one.

use std::collections::{
    BTreeMap,
    BTreeSet,
};

use co_core::{
    At,
    Body,
};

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

    /// The last take of `row` since the conversation began that its taker's chat is `running`, or its last way back to the row's
    /// own one: when, which conversation it left, and the row that it joined. A take from before tells of an earlier
    /// conversation, which may have had the same name.
    fn last_left(
        &self,
        row: &str,
        running: &Running,
    ) -> Option<(At, Option<&str>, Option<&str>)> {
        let events = self.events.iter().rev();
        let mut since = events.take_while(|event| event.at > running.since);
        since.find_map(|event| match &event.body {
            Body::Taken(taken) if Row::id_of(&taken.row) == row => Some((
                event.at,
                taken.leaves.as_deref(),
                taken.said.joins.as_deref(),
            )),
            Body::WentBack(back) if back.row == row => {
                Some((event.at, Some(back.leaves.as_str()), None))
            }
            _ => None,
        })
    }

    /// When the chat of who has `row` left the conversation that it is `running` for that row, by the row's own last take.
    pub fn left_for(&self, row: &str, running: &Running) -> Option<At> {
        let (at, left, _) = self.last_left(row, running)?;
        (left == Some(&running.conversation)).then_some(at)
    }

    /// Whether `row` begins in another conversation than the one that its taker's chat is `running`, by its last take, or by that
    /// of the row which it was taken with. `plan` is the task's, which tells whether that row is still ahead.
    pub fn leaves_for(&self, plan: &Plan, row: &str, running: &Running) -> bool {
        let Some((_, _, joins)) = self.last_left(row, running) else {
            return false;
        };
        let first = joins.filter(|first| {
            // The rows of a piece whose first one was let go, or is over, begin with nothing.
            let ahead = |first: Row| self.take_of(&first).is_some();
            *first != row && plan.open_row(first).is_some_and(ahead)
        });
        let mut rows = [Some(row), first].into_iter().flatten();
        rows.any(|row| self.left_for(row, running).is_some())
    }
}
