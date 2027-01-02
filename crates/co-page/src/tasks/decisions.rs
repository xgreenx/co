//! The owner's decisions that stand in a task.

use std::cmp::Reverse;

use co_core::DecisionId;
use co_ledger::{
    Day,
    decisions::{
        Decision,
        Level,
        Reach,
        RowName,
    },
};
use co_shown::Line;
use serde::{
    Deserialize,
    Serialize,
};

use crate::{
    decisions::Places,
    reader::Reader,
};

/// One of the owner's decisions that stands in a task: recorded in it, or holding for it or some of its rows.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Decided {
    /// Its id.
    pub id: DecisionId,
    /// The day the owner said it.
    pub day: Day,
    /// The line it settles.
    pub text: Option<Line>,
    /// The rows of the task's plan that it holds for alone, those whose name the page may show; empty where it names none.
    pub rows: Vec<RowName>,
}

impl Reader {
    /// `standing`, the decisions of `task`, the last said first. One with any text that names what the page never shows
    /// is missing.
    pub(crate) fn decided(
        &self,
        task: &str,
        standing: &[&Decision],
        places: &Places,
    ) -> Vec<Decided> {
        let shown = standing
            .iter()
            .filter_map(|decision| Some((decision, self.repos_of(decision, places)?)));
        let mut decided: Vec<Decided> = shown
            .map(|(decision, repos)| Decided {
                id: decision.id,
                day: decision.said.day(),
                text: self.line(&decision.settles, &repos),
                rows: match decision.reach.as_ref().map(Reach::level) {
                    Some(Level::Task { task: of, rows }) if of.as_str() == task => {
                        let rows = rows.iter();
                        rows.filter_map(|row| self.row_name(row, &repos)).collect()
                    }
                    _ => Vec::new(),
                },
            })
            .collect();
        decided.sort_by_key(|decided| Reverse((decided.day, decided.id)));
        decided
    }
}
