//! How the rows of a task's plan stand ended, as its log tells it.

use std::collections::BTreeMap;

use co_core::Body;

use super::Task;
use crate::Row;

/// How a row ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowEnd {
    /// Its work is done.
    Done,
    /// It was given up or cancelled, or its design split it into other rows.
    GivenUp,
}

/// The rows that ended and did not open again, by id.
#[derive(Clone, Debug, Default)]
pub struct RowEnds<'t>(BTreeMap<&'t str, RowEnd>);

impl<'t> RowEnds<'t> {
    /// Takes in what `body` says of a row's end, or that it is open again.
    pub fn hear(&mut self, body: &'t Body) {
        let (row, end) = match body {
            Body::Finished(finished) => match finished.dropped {
                None => (&finished.row, Some(RowEnd::Done)),
                Some(_) => (&finished.row, Some(RowEnd::GivenUp)),
            },
            Body::RowCancelled(cancelled) => (
                &cancelled.row,
                cancelled.state.as_ref().map(|_| RowEnd::GivenUp),
            ),
            Body::LookEnded(look) if look.found.fails() => (&look.row, None),
            Body::LookLater(later) => (&later.row, None),
            Body::RowOpened(opened) => (&opened.row, None),
            // A lead opens a row in the plan by hand too, which no event tells before somebody takes it.
            Body::Taken(taken) => (&taken.row, None),
            _ => return,
        };
        let row = Row::id_of(row);
        match end {
            Some(end) => self.0.insert(row, end),
            None => self.0.remove(row),
        };
    }

    /// How `row` stands ended; none while it is open.
    pub fn of(&self, row: &str) -> Option<RowEnd> {
        self.0.get(Row::id_of(row)).copied()
    }
}

impl Task {
    /// The rows that ended since the task took the message of a chat; none where it took none.
    pub fn ended_since_message(&self) -> RowEnds<'_> {
        let since = self
            .events
            .iter()
            .skip_while(|event| !matches!(event.body, Body::Chatted(_)));
        let mut ends = RowEnds::default();
        for event in since {
            ends.hear(&event.body);
        }
        ends
    }
}
