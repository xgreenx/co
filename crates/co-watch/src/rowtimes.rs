//! The count of a week's rows by their points: the time each was given, the time it took, and what that time went to.

use std::{
    collections::BTreeMap,
    fmt,
    ops::Range,
    sync::Arc,
};

use co_ledger::{
    gripes::Minutes,
    times::Times,
};
use co_run::Runs;
use co_store::{
    Points,
    store::ReadStore,
    task::{
        Beside,
        Clock,
        Helped,
        Tasks as _,
    },
};
use jiff::{
    SignedDuration,
    Timestamp,
};

use crate::{
    duty::PassError,
    rowruns::Ran,
};

/// A row that ended: its time until its last merge, and from there to its end.
#[derive(Clone, Copy, Debug)]
struct Took {
    clock: Clock,
    after: SignedDuration,
}

/// The rows of a week that ended with a merge, by their points. It reads as a paragraph; as nothing without any.
#[derive(Debug, Default)]
pub(crate) struct RowTimes {
    rows: BTreeMap<Option<Points>, Vec<Took>>,
    times: Option<Times>,
}

impl RowTimes {
    /// The rows of `store` that ended in `week`, against `times`, with the waits for a turn that `runs` tells.
    pub(crate) fn of(
        store: &ReadStore,
        runs: &Runs,
        times: Option<Times>,
        week: &Range<Timestamp>,
    ) -> Result<RowTimes, PassError> {
        let mut rows: BTreeMap<Option<Points>, Vec<Took>> = BTreeMap::new();
        let roster = store.roster()?;
        let tasks = store.tasks()?.tasks;
        let ended = tasks.iter().map(|task| (task, task.ended_in(week)));
        let ended: Vec<_> = ended.filter(|(_, ended)| !ended.is_empty()).collect();
        let takes = ended.iter().flat_map(|(task, ended)| {
            let takes = ended.iter().filter_map(|row| task.row_takes.get(row.row));
            takes.map(|take| take.at)
        });
        let (ran, helped): (Vec<Ran>, _) = match takes.min() {
            Some(first) => {
                let every = tasks.iter().map(Arc::as_ref);
                let entries = runs.added_since(first)?;
                let ran = entries.iter().map(|entry| Ran::of(entry, false));
                (ran.collect(), Helped::of(every, first.into()))
            }
            None => Default::default(),
        };
        for (task, ended) in ended {
            let plan = store.plan(&task.id)?.rows();
            for row in ended {
                let written = plan.iter().find(|one| one.id() == row.row);
                let own = ran.iter().filter(|one| one.waited_for(task, row.row));
                let mut held = written
                    .map(|written| roster.held_times(task, written))
                    .unwrap_or_default();
                let take = task.row_takes.get(row.row);
                held.extend(
                    take.into_iter()
                        .flat_map(|take| roster.rest_times(&take.name)),
                );
                let beside = Beside {
                    turns: own.filter_map(|one| one.turn(row.merged)).collect(),
                    held,
                    helped: helped.beside(task, row.row),
                    ..Beside::default()
                };
                let clock = task.clock(row.row, &(row.took..row.merged), &beside);
                let points = written.and_then(|one| one.points);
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
                let within = |row: &&Took| {
                    row.clock.used() <= SignedDuration::from_mins(i64::from(given.0))
                };
                let kept = rows.iter().filter(within).count();
                write!(f, ", given {given}: {kept} of {} in time", rows.len())?;
            } else {
                write!(f, ": {} rows", rows.len())?;
            }
            write!(
                f,
                "; used {}, of it {} of work, {} for reviews, {} in a queue; {} from the merge to the end",
                RowTimes::median(rows, |row| row.clock.used()),
                RowTimes::median(rows, |row| row.clock.work.whole()),
                RowTimes::median(rows, |row| row.clock.reviews),
                RowTimes::median(rows, |row| row.clock.queue),
                RowTimes::median(rows, |row| row.after),
            )?;
        }
        Ok(())
    }
}
