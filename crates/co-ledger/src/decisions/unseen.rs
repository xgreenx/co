//! The decisions for a member's own rows that the member was not shown.

use std::collections::{BTreeMap, BTreeSet};

use co_core::TaskId;
use co_store::Row;
use co_store::task::Tasks;
use serde::{Deserialize, Serialize};

use super::{Held, Hold, Ledger, Level, Moment, RowName};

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

impl OwnRows {
    /// Adds those of `rows`, the plan rows of `task`, that are open and `name` owns.
    pub fn add(&mut self, task: &TaskId, rows: &[Row], name: &str) {
        let own = rows.iter().filter(|row| row.open() && row.owned_by(name));
        let rows: BTreeSet<RowName> = own.filter_map(|row| row.id().parse().ok()).collect();
        if !rows.is_empty() {
            self.0.entry(task.clone()).or_default().extend(rows);
        }
    }

    /// Whether what holds for `level` holds for one of them by its task or its name.
    fn under(&self, level: &Level) -> bool {
        match level {
            Level::Task { task, rows } => self
                .0
                .get(task)
                .is_some_and(|own| rows.is_empty() || rows.iter().any(|row| own.contains(row))),
            Level::Repository(_) | Level::Project(_) | Level::Company => false,
        }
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
                let told = self.told.get(&held.decision.id).copied().unwrap_or_default();
                told <= since.up_to && since.rows.under(held.reach.level())
            })
        };
        self.current()
            .filter_map(|decision| {
                let reach = decision.reach.as_ref()?;
                rows.under(reach.level()).then_some(Held { decision, reach })
            })
            .filter(|held| !seen(held) && self.hold(held.decision, moment) == Hold::Holds)
            .collect()
    }
}
