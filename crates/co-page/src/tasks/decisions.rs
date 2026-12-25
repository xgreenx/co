//! The owner's decisions that stand in a task.

use std::cmp::Reverse;

use co_core::{DecisionId, TaskId};
use co_ledger::Day;
use co_ledger::decisions::Decision;
use co_shown::Line;
use serde::{Deserialize, Serialize};

use crate::decisions::Places;
use crate::plans::Planned;
use crate::reader::Reader;

/// One of the owner's decisions that stands in a task: recorded in it, or holding for it or some of its rows.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Decided {
    /// Its id.
    pub id: DecisionId,
    /// The day the owner said it.
    pub day: Day,
    /// The line it settles.
    pub text: Option<Line>,
    /// The rows of the task it holds for alone, less those the page never shows; none for one of the whole task.
    pub rows: Vec<Line>,
}

impl Reader {
    /// `standing`, the decisions of `task`, which has this `plan`, the last said first. One with any text that names what
    /// the page never shows is missing, and one that holds for such rows alone.
    pub(crate) fn decided(
        &self,
        standing: &[&Decision],
        places: &Places,
        task: &TaskId,
        plan: &Planned,
    ) -> Vec<Decided> {
        let own = places.of_task(task.as_str()).unwrap_or_default();
        let shown = standing
            .iter()
            .filter_map(|decision| Some((decision, self.repos_of(decision, places)?)));
        let mut decided: Vec<Decided> = shown
            .filter_map(|(decision, repos)| {
                Some(Decided {
                    id: decision.id,
                    day: decision.said.day(),
                    text: self.line(&decision.settles, &repos),
                    rows: self.rows_of(decision, task, Some(plan), own)?,
                })
            })
            .collect();
        decided.sort_by_key(|decided| Reverse((decided.day, decided.id)));
        decided
    }
}
