//! The owner's decisions that hold for a task.

use std::cmp::Reverse;

use co_core::{DecisionId, Line, Repo};
use co_ledger::Day;
use co_ledger::decisions::Held;
use serde::{Deserialize, Serialize};

use crate::reader::Reader;

/// One of the owner's decisions that holds for a task or some of its rows.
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
    /// `held`, the decisions of a task, the last said first. One with any text that names what the page never shows is
    /// missing.
    pub(super) fn decided(&self, held: &[Held<'_>], repos: &[Repo]) -> Vec<Decided> {
        let shown = held
            .iter()
            .filter(|held| !self.hides(held.decision, Some(held.reach), repos));
        let mut decided: Vec<Decided> = shown
            .map(|Held { decision, .. }| Decided {
                id: decision.id,
                day: decision.said.day(),
                text: self.line(&decision.settles, repos),
            })
            .collect();
        decided.sort_by_key(|decided| Reverse((decided.day, decided.id)));
        decided
    }
}
