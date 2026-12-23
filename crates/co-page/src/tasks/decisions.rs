//! The owner's decisions that hold for a task.

use std::cmp::Reverse;

use co_core::{DecisionId, Line, Repo, TaskId};
use co_ledger::Day;
use co_ledger::decisions::{Decision, Ends, Held, Level};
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
    /// `held`, the decisions of `task`, the last said first. One with any text that names what the page never shows is
    /// missing.
    pub(super) fn decided(&self, task: &TaskId, held: &[Held<'_>], repos: &[Repo]) -> Vec<Decided> {
        let shown = held.iter().filter(|held| !self.hides(task, held, repos));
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

    fn hides(&self, task: &TaskId, held: &Held<'_>, repos: &[Repo]) -> bool {
        let Decision {
            id,
            words,
            settles,
            task: recorded_in,
            source,
            supersedes,
            asked,
            word,
            at: _,
            said: _,
            reach: _,
        } = held.decision;
        let rows = match held.reach.level() {
            Level::Task { rows, .. } => rows.as_slice(),
            Level::Repository(_) | Level::Project(_) | Level::Company => &[],
        };
        let ended_by = match held.reach.ends() {
            Ends::When(event) => Some(event.as_str()),
            Ends::Used | Ends::Rows | Ends::Task | Ends::On(_) | Ends::Replaced => None,
        };
        let ids = [id.to_string(), source.to_string()].into_iter();
        let ids = ids.chain(supersedes.map(|id| id.to_string()));
        let made: Vec<String> = ids.chain(rows.iter().map(ToString::to_string)).collect();
        let texts = [task.as_str(), words, settles].into_iter();
        let texts = texts
            .chain(recorded_in.as_deref())
            .chain(asked.as_deref())
            .chain(word.as_ref().map(|word| word.sentence.as_str()))
            .chain(ended_by);
        self.screen.names(texts.chain(made.iter().map(String::as_str)), repos)
    }
}
