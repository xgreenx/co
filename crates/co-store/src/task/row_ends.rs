//! What a task's log tells of its plan's rows: what each was split into, and how it stands ended.

use std::collections::BTreeMap;

use co_core::{
    At,
    Body,
    ChatMessage,
};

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

impl RowEnd {
    /// The row that `body` is about, by its id, and how it ended; no end where `body` says that it is open again. None for
    /// a body that says nothing of a row's end.
    fn said(body: &Body) -> Option<(&str, Option<RowEnd>)> {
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
            // An older log tells of a row that a lead opened in the plan by its take alone.
            Body::Taken(taken) => (&taken.row, None),
            _ => return None,
        };
        Some((Row::id_of(row), end))
    }
}

/// When a row ended that did not open again, and how.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EndedRow {
    /// How.
    pub end: RowEnd,
    /// When.
    pub at: At,
    /// Which event of the task's log says so, from 0.
    pub line: usize,
}

/// The rows that ended and did not open again, by id.
#[derive(Clone, Debug, Default)]
pub struct RowEnds<'t>(BTreeMap<&'t str, RowEnd>);

impl<'t> RowEnds<'t> {
    /// Takes in what `body` says of a row's end, or that it is open again.
    pub fn hear(&mut self, body: &'t Body) {
        match RowEnd::said(body) {
            Some((row, Some(end))) => self.0.insert(row, end),
            Some((row, None)) => self.0.remove(row),
            None => None,
        };
    }

    /// How `row` stands ended; none while it is open.
    pub fn of(&self, row: &str) -> Option<RowEnd> {
        self.0.get(Row::id_of(row)).copied()
    }
}

impl Task {
    /// The ids of the rows that the merged design of the row `id` split it into, without the parts of those.
    pub fn parts_of<'t>(&'t self, id: &'t str) -> impl Iterator<Item = &'t str> {
        let parts = self.designed.iter();
        parts
            .filter(move |(row, design)| {
                Row::id_of(&design.of) == id && row.as_str() != id
            })
            .map(|(row, _)| row.as_str())
    }

    /// The ids of the row `named` and of all that merged designs split it into.
    pub fn with_parts<'t>(&'t self, named: &'t str) -> Vec<&'t str> {
        let mut rows = vec![Row::id_of(named)];
        let mut next = 0;
        while let Some(&large) = rows.get(next) {
            let parts = self.parts_of(large);
            let new: Vec<&str> = parts.filter(|row| !rows.contains(row)).collect();
            rows.extend(new);
            next += 1;
        }
        rows
    }

    /// The rows that ended and did not open again, by id. One that is said to have ended so twice ended the first time.
    pub fn ended_rows(&self) -> BTreeMap<&str, EndedRow> {
        let mut ended: BTreeMap<&str, EndedRow> = BTreeMap::new();
        for (line, event) in self.events.iter().enumerate() {
            match RowEnd::said(&event.body) {
                Some((row, Some(end))) => {
                    if ended.get(row).is_none_or(|before| before.end != end) {
                        let at = event.at;
                        ended.insert(row, EndedRow { end, at, line });
                    }
                }
                Some((row, None)) => {
                    ended.remove(row);
                }
                None => {}
            }
        }
        ended
    }

    /// The rows that ended since the task took `message` of a chat; none where it did not take it.
    pub fn ended_since(&self, message: &ChatMessage) -> RowEnds<'_> {
        let is_taken = |body: &Body| matches!(body, Body::Chatted(chatted) if chatted.message == *message);
        let since = self
            .events
            .iter()
            .skip_while(|event| !is_taken(&event.body));
        let mut ends = RowEnds::default();
        for event in since {
            ends.hear(&event.body);
        }
        ends
    }
}
