//! The owner's decisions that stand in a task.

use std::cmp::Reverse;

use co_core::DecisionId;
use co_ledger::{
    Day,
    decisions::Decision,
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
}

impl Reader {
    /// `standing`, the decisions of a task, the last said first. One with any text that names what the page never shows
    /// is missing.
    pub(crate) fn decided(
        &self,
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
            })
            .collect();
        decided.sort_by_key(|decided| Reverse((decided.day, decided.id)));
        decided
    }
}
