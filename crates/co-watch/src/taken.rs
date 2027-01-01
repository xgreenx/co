//! One take of rows of a plan: the time it has, and what each of its rows used of it.

use co_ledger::{
    gripes::Minutes,
    times::Times,
};
use co_store::{
    Row,
    roster::Roster,
    task::{
        Beside,
        Clock,
        Helped,
        Take,
        Task,
        Turned,
    },
};
use jiff::Timestamp;

use crate::{
    placeline::PlaceWaits,
    rowruns::{
        RowRuns,
        RunTimes,
    },
};

/// What stands outside the log of a row's task and tells what its time went to.
#[derive(Clone, Copy)]
pub(crate) struct Rests<'r> {
    /// It tells when the owner held a row, and when its member was at rest.
    pub(crate) roster: &'r Roster,
    /// When each member reviewed requests of others.
    pub(crate) helped: &'r Helped,
    /// When the runs of each row waited and went.
    pub(crate) runs: &'r RowRuns,
    /// When its finished change waited for a place.
    pub(crate) places: &'r PlaceWaits,
}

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

    /// What the time of its `row` went to until `until`.
    pub(crate) fn clock(&self, row: &Row, rests: Rests<'_>, until: Timestamp) -> Clock {
        self.turned(row, rests, until).until(until)
    }

    /// The same as of its last turn before `until`.
    pub(crate) fn turned(&self, row: &Row, rests: Rests<'_>, until: Timestamp) -> Turned {
        let mut held = rests.roster.held_times(self.task, row);
        held.extend(rests.roster.rest_times(&self.take.name));
        let since = self.take.at.into()..until;
        let helped = rests.helped.beside(self.task, row.id());
        let RunTimes { turns, tests } = rests.runs.times(self.task, row.id(), until);
        let beside = Beside {
            turns,
            tests,
            places: rests.places.of(self.task, row.id()),
            held,
            helped,
        };
        self.task.turned(row.id(), &since, &beside)
    }
}
