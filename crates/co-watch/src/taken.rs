//! One take of rows of a plan: the time it has, and what each of its rows used of it.

use std::fmt;
use std::ops::Range;

use co_ledger::gripes::Minutes;
use co_ledger::times::Times;
use co_store::Row;
use co_store::roster::Roster;
use co_store::task::{Beside, Clock, Take, Task};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

/// The rows that one member took together: they have one time.
pub(crate) struct Taken<'t> {
    task: &'t Task,
    /// Their short names, as the log has them.
    pub(crate) rows: Vec<&'t str>,
    /// The first of their takes.
    pub(crate) take: &'t Take,
}

impl<'t> Taken<'t> {
    /// The take that gave `row` of `task` last; none for a row that nobody has.
    pub(crate) fn of(task: &'t Task, row: &str) -> Option<Taken<'t>> {
        task.row_takes.get(row)?;
        let rows = task.taken_with(row);
        let takes = rows.iter().filter_map(|row| task.row_takes.get(*row));
        let take = takes.min_by_key(|take| take.at)?;
        Some(Taken { task, rows, take })
    }

    /// The time its rows have together, by their points in `plan`; none where those give no time.
    pub(crate) fn given(&self, times: &Times, plan: &[Row]) -> Option<Minutes> {
        let own = plan.iter().filter(|row| self.rows.contains(&row.id()));
        let given = times.given(own).minutes;
        (given != Minutes::default()).then_some(given)
    }

    /// What the time of its `row` went to until `until`; `turns` tells when its runs waited.
    pub(crate) fn clock(&self, row: &Row, roster: &Roster, turns: Vec<Range<Timestamp>>, until: Timestamp) -> Clock {
        let held = roster.held_times(&self.task.id, row.id());
        let since = self.take.at.into()..until;
        self.task.clock(row.id(), &since, &Beside { turns, held })
    }
}

/// The time a row has and what it used of it. It reads as `40 min of 55 min used, 15 min left`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimeUsed {
    /// The time that it has together with the rows taken with it.
    pub given: Minutes,
    /// What it used.
    pub used: Minutes,
}

impl fmt::Display for TimeUsed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let TimeUsed { given, used } = self;
        write!(f, "{used} of {given} used, ")?;
        match given.0.checked_sub(used.0) {
            Some(left) => write!(f, "{} left", Minutes(left)),
            None => write!(f, "{} over", Minutes(used.0.abs_diff(given.0))),
        }
    }
}
