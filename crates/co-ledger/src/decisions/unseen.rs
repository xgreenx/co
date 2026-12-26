//! The decisions that a member was not told: those for its own rows, and those that hold wider than for one task.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fmt,
    mem,
};

use co_core::TaskId;
use co_store::{
    Row,
    task::Tasks,
};
use serde::{
    Deserialize,
    Serialize,
};

use super::{
    Decision,
    Held,
    Hold,
    Ledger,
    Level,
    Moment,
    RowName,
    Work,
    asker::Nearness,
};

/// The open plan rows a member owns, by their task.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct OwnRows(BTreeMap<TaskId, BTreeSet<RowName>>);

/// How far a member was shown the decisions.
#[derive(Clone, Copy, Debug)]
pub struct Since<'s> {
    /// The lines of the log there were, [`Ledger::lines`].
    pub up_to: u64,
    /// The rows it owned then.
    pub rows: &'s OwnRows,
}

/// The last word on whom a decision holds for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Told {
    /// Its line in the log, from 1.
    pub line: u64,
    /// Who wrote it, where that is known.
    pub by: Option<String>,
}

/// How far a member heard of the decisions that hold wider than for one task.
#[derive(Clone, Copy, Debug)]
pub struct Heard<'s> {
    /// The member's name.
    pub name: &'s str,
    /// The lines of the log there were, [`Ledger::lines`].
    pub up_to: u64,
}

impl OwnRows {
    /// Adds those of `rows`, the plan rows of `task`, that are open and `name` owns.
    pub fn add(&mut self, task: &TaskId, rows: &[Row], name: &str) {
        let own = rows.iter().filter(|row| row.open() && row.owned_by(name));
        let rows: BTreeSet<RowName> =
            own.filter_map(|row| row.id().parse().ok()).collect();
        if !rows.is_empty() {
            self.0.entry(task.clone()).or_default().extend(rows);
        }
    }

    /// Whether it names none.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Takes out those that `stops` holds, asked by task and row, and gives them.
    pub fn take_held(&mut self, stops: impl Fn(&TaskId, &RowName) -> bool) -> OwnRows {
        let mut held = OwnRows::default();
        for (task, rows) in mem::take(&mut self.0) {
            let (stopped, going): (BTreeSet<RowName>, BTreeSet<RowName>) =
                rows.into_iter().partition(|row| stops(&task, row));
            for (whose, rows) in [(&mut held, stopped), (&mut *self, going)] {
                if !rows.is_empty() {
                    whose.0.insert(task.clone(), rows);
                }
            }
        }
        held
    }

    /// Whether what holds for `level` holds for one of them by its task or its name.
    fn under(&self, level: &Level) -> bool {
        match level {
            Level::Task { task, rows } => self.0.get(task).is_some_and(|own| {
                rows.is_empty() || rows.iter().any(|row| own.contains(row))
            }),
            Level::Repository(_) | Level::Project(_) | Level::Company => false,
        }
    }
}

impl fmt::Display for OwnRows {
    /// Each as `T-0001/Row`, in order.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let rows = self
            .0
            .iter()
            .flat_map(|(task, rows)| rows.iter().map(move |row| (task, row)));
        for (at, (task, row)) in rows.enumerate() {
            let between = if at == 0 { "" } else { ", " };
            write!(f, "{between}{task}/{row}")?;
        }
        Ok(())
    }
}

impl Ledger {
    /// How many lines of the log it was read from.
    pub fn lines(&self) -> u64 {
        self.lines
    }

    /// The decisions that hold at `moment` for `rows` or their whole tasks, oldest first, without those the member was
    /// shown by `since`: recorded or sorted by then, and for a row it owned then. One for a repository, a project or
    /// the company is no row's.
    pub fn unseen<'l>(
        &'l self,
        rows: &OwnRows,
        since: Option<Since<'_>>,
        moment: &Moment<'_, impl Tasks + ?Sized>,
    ) -> Vec<Held<'l>> {
        let seen = |held: &Held<'_>| {
            since.is_some_and(|since| {
                let told = self.told.get(&held.decision.id).map_or(0, |told| told.line);
                told <= since.up_to && since.rows.under(held.reach.level())
            })
        };
        self.current()
            .filter_map(|decision| {
                let reach = decision.reach.as_ref()?;
                rows.under(reach.level())
                    .then_some(Held { decision, reach })
            })
            .filter(|held| !seen(held) && self.hold(held.decision, moment) == Hold::Holds)
            .collect()
    }

    /// The decisions that hold at `moment` for the company, or for a repository or a project of `work`, oldest first: those
    /// recorded or sorted since `heard`, but for what its member wrote itself.
    pub fn unheard<'l>(
        &'l self,
        work: &Work,
        heard: Heard<'_>,
        moment: &Moment<'_, impl Tasks + ?Sized>,
    ) -> Vec<Held<'l>> {
        let own = |by: Option<&String>| by.is_some_and(|by| by == heard.name);
        let new = |decision: &Decision| {
            let told = self.told.get(&decision.id);
            told.is_some_and(|told| told.line > heard.up_to && !own(told.by.as_ref()))
                && !own(decision.by.as_ref())
        };
        self.current()
            .filter(|decision| new(decision))
            .filter_map(|decision| {
                let reach = decision.reach.as_ref()?;
                let near = work.near(reach.level());
                let wide = matches!(
                    near,
                    Nearness::Repository | Nearness::Project | Nearness::Company
                );
                wide.then_some(Held { decision, reach })
            })
            .filter(|held| self.hold(held.decision, moment) == Hold::Holds)
            .collect()
    }
}
