//! The count of a week's rows by their points: the time each was given, the time it took, and what that time went to.

use std::collections::BTreeMap;
use std::fmt;
use std::ops::Range;

use co_core::{ConfigError, Refusal};
use co_ledger::gripes::Minutes;
use co_ledger::times::Times;
use co_run::{Entry, Runs, RunsError};
use co_store::roster::{Roster, RosterError};
use co_store::store::{ReadStore, StoreError};
use co_store::task::{Beside, Clock, Task, TaskFile, Tasks as _};
use co_store::{Plan, Points};
use jiff::{SignedDuration, Timestamp};
use thiserror::Error;

/// Why the rows were not counted.
#[derive(Debug, Error)]
pub enum CountError {
    /// The table of times did not read.
    #[error(transparent)]
    Times(#[from] ConfigError),
    /// The tasks or a plan did not read.
    #[error(transparent)]
    Store(#[from] StoreError),
    /// The roster did not read.
    #[error(transparent)]
    Roster(#[from] RosterError),
    /// The open questions did not read.
    #[error(transparent)]
    Questions(#[from] Refusal),
    /// The queue of runs did not read.
    #[error(transparent)]
    Runs(#[from] RunsError),
}

/// The waits of a row's runs for their turns.
pub(crate) trait RowTurns {
    /// When a run of the member that took `row` of `task` waited for its turn since that take.
    fn turns(&self, task: &Task, row: &str) -> Result<Vec<Range<Timestamp>>, RunsError>;
}

impl RowTurns for Runs {
    fn turns(&self, task: &Task, row: &str) -> Result<Vec<Range<Timestamp>>, RunsError> {
        let Some(take) = task.row_takes.get(row) else {
            return Ok(Vec::new());
        };
        let entries = self.added_since(take.at)?;
        Ok(entries.iter().filter_map(|entry| entry.turn(task, row)).collect())
    }
}

/// The wait of a run.
trait EntryTurn {
    /// When it waited, for one that the member that took `row` of `task` asked for, and that names no other row.
    fn turn(&self, task: &Task, row: &str) -> Option<Range<Timestamp>>;
}

impl EntryTurn for Entry {
    fn turn(&self, task: &Task, row: &str) -> Option<Range<Timestamp>> {
        let what = &self.what;
        let own = what.owner == task.row_takes.get(row)?.name
            && what.task.as_ref().is_some_and(|id| id.as_str() == task.id)
            && what.row.as_deref().is_none_or(|named| named == row);
        own.then_some(self.added.into()..self.started?.into())
    }
}

/// A row that ended: its time until its last merge, and from there to its end.
#[derive(Clone, Copy, Debug)]
struct Took {
    clock: Clock,
    after: SignedDuration,
}

/// The rows of a week that ended with a merge, by their points. It reads as a paragraph; as nothing without any.
#[derive(Debug, Default)]
pub struct RowTimes {
    rows: BTreeMap<Option<Points>, Vec<Took>>,
    times: Option<Times>,
}

impl RowTimes {
    /// The rows of `store` that ended in `week`, against `times`, with the waits for a turn that `runs` tells.
    pub fn of(
        store: &ReadStore,
        runs: &Runs,
        times: Option<Times>,
        week: &Range<Timestamp>,
    ) -> Result<RowTimes, CountError> {
        let mut rows: BTreeMap<Option<Points>, Vec<Took>> = BTreeMap::new();
        let roster = Roster::of(store)?;
        let tasks = store.tasks()?.tasks;
        let ended = tasks.iter().map(|task| (task, task.ended_in(week)));
        let ended: Vec<_> = ended.filter(|(_, ended)| !ended.is_empty()).collect();
        let takes = ended.iter().flat_map(|(task, ended)| {
            let takes = ended.iter().filter_map(|row| task.row_takes.get(row.row));
            takes.map(|take| take.at)
        });
        let entries = match takes.min() {
            Some(first) => runs.added_since(first)?,
            None => Vec::new(),
        };
        for (task, ended) in ended {
            let plan = Plan::from(store.text(&task.id, TaskFile::Plan)?.as_str()).rows();
            for row in ended {
                let beside = Beside {
                    turns: entries.iter().filter_map(|entry| entry.turn(task, row.row)).collect(),
                    held: roster.held_times(&task.id, row.row),
                };
                let Some(clock) = task.clock(row.row, row.merged, &beside) else {
                    continue;
                };
                let points = plan.iter().find(|one| one.id() == row.row).and_then(|one| one.points);
                rows.entry(points).or_default().push(Took {
                    clock,
                    after: row.at.duration_since(row.merged).max(SignedDuration::ZERO),
                });
            }
        }
        Ok(RowTimes { rows, times })
    }

    /// The median of `of` over `rows`, in whole minutes.
    fn median(rows: &[Took], of: impl Fn(&Took) -> SignedDuration) -> Minutes {
        let mut all: Vec<Minutes> = rows.iter().map(|row| of(row).into()).collect();
        all.sort_unstable();
        all.get(all.len() / 2).copied().unwrap_or_default()
    }
}

impl fmt::Display for RowTimes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.rows.is_empty() {
            return Ok(());
        }
        f.write_str(
            "\n\nRows that ended with a merge in that time, by points. Each time is the middle one of its rows:",
        )?;
        for (points, rows) in &self.rows {
            match points {
                Some(points) => write!(f, "\n- {points} points")?,
                None => f.write_str("\n- no points")?,
            }
            let given = points.and_then(|points| self.times.as_ref()?.time(points));
            if let Some(given) = given {
                let within = |row: &&Took| row.clock.used() <= SignedDuration::from_mins(i64::from(given.0));
                let kept = rows.iter().filter(within).count();
                write!(f, ", given {given}: {kept} of {} in time", rows.len())?;
            } else {
                write!(f, ": {} rows", rows.len())?;
            }
            write!(
                f,
                "; used {}, of it {} of work, {} for reviews, {} in a queue; {} from the merge to the end",
                RowTimes::median(rows, |row| row.clock.used()),
                RowTimes::median(rows, |row| row.clock.work),
                RowTimes::median(rows, |row| row.clock.reviews),
                RowTimes::median(rows, |row| row.clock.queue),
                RowTimes::median(rows, |row| row.after),
            )?;
        }
        Ok(())
    }
}
