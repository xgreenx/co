//! `page.decisions`: every decision of the owner, and what replaced it.

use std::collections::HashMap;
use std::iter;
use std::sync::Arc;

use co_core::daemon::{Route, Serves};
use co_core::{DecisionId, Line, Refusal, Repo, Screens, TaskId};
use co_ledger::Day;
use co_ledger::decisions::{Decision, Ends, Ledger, Level, Reach};
use co_messages::members::KeptStaff;
use co_store::index::Index;
use co_store::store::Store;
use serde::{Deserialize, Serialize};

use crate::reader::{Reader, repos};

/// `page.decisions`: the owner's decisions, the last recorded first.
pub struct DecisionsRoute;

impl DecisionsRoute {
    /// How many decisions one answer holds at most.
    pub const MOST: usize = 500;
}

impl Route for DecisionsRoute {
    const NAME: &'static str = "page.decisions";
    type Ask = Ask;
    type Answer = Decisions;
    const WRITES: bool = false;
}

/// Which decisions are asked for.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ask {
    /// The task they were recorded in or hold for; every one without it.
    pub task: Option<TaskId>,
    /// The decision below which the answer starts; the last recorded without one.
    pub before: Option<DecisionId>,
}

/// The decisions asked for.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Decisions {
    /// They, the last recorded first.
    pub decisions: Vec<OwnerSaid>,
    /// The `before` of the ask that goes on where this answer ends; none when it holds the first decision.
    pub next: Option<DecisionId>,
    /// How many of those asked for are missing, since the log of a task they name cannot be read.
    pub unread: usize,
}

/// One decision.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OwnerSaid {
    /// Its id.
    pub id: DecisionId,
    /// The day the owner said it.
    pub day: Day,
    /// The task it was recorded in.
    pub task: Option<TaskId>,
    /// The owner's words, cut where they are long.
    pub words: Option<Line>,
    /// The line it settles.
    pub settles: Option<Line>,
    /// The decision that replaced it.
    pub replaced_by: Option<DecisionId>,
}

/// The `page.decisions` route's handler.
pub struct EveryDecision {
    /// The store, for the decisions.
    pub store: Arc<Store>,
    /// The tasks.
    pub staff: Arc<KeptStaff>,
    /// Where each ask gets the judge of what it answers.
    pub screens: Arc<dyn Screens>,
}

impl Serves for EveryDecision {
    type Route = DecisionsRoute;
    type Error = Refusal;

    /// The decisions of the ask. One that names what the list holds is missing, and so is one that such a decision
    /// replaced: it would stand as one that holds.
    fn serve(&self, ask: Ask) -> Result<Decisions, Refusal> {
        let reader = Reader::of(&self.staff, &*self.screens)?;
        let ledger = Ledger::of(&*self.store)?;
        self.staff.read(|index, _| {
            let places = Places::of(index);
            let asked: Vec<(&Decision, Option<&Decision>)> = ledger
                .history()
                .into_iter()
                .filter(|(decision, _)| ask.task.as_ref().is_none_or(|task| concerns(decision, task)))
                .collect();
            let shows = |decision: &Decision| {
                let repos = places.of_decision(decision)?;
                (!reader.hides(decision, decision.reach.as_ref(), &repos)).then_some(repos)
            };
            let mut shown = asked
                .iter()
                .filter(|(decision, _)| ask.before.is_none_or(|before| decision.id < before))
                .filter(|(_, by)| by.is_none_or(|by| shows(by).is_some()))
                .filter_map(|(decision, by)| Some(reader.said(decision, *by, &shows(decision)?)));
            let decisions: Vec<OwnerSaid> = shown.by_ref().take(DecisionsRoute::MOST).collect();
            let next = shown.next().and(decisions.last()).map(|last| last.id);
            let unread = asked.iter().filter(|(decision, _)| {
                places.of_decision(decision).is_none() && !reader.hides(decision, decision.reach.as_ref(), &[])
            });
            Decisions {
                decisions,
                next,
                unread: unread.count(),
            }
        })
    }
}

/// The repositories of each task whose log reads.
struct Places<'t>(HashMap<&'t str, Vec<Repo>>);

impl<'t> Places<'t> {
    fn of(index: &'t Index) -> Places<'t> {
        Places(index.tasks().map(|task| (task.id.as_str(), repos(task))).collect())
    }

    /// The repositories of the tasks `decision` was recorded in and holds for, and the one it holds for: a bare `#7`
    /// in its texts is a pull request of one of them. None where one of the tasks does not read.
    fn of_decision(&self, decision: &Decision) -> Option<Vec<Repo>> {
        let tasks = decision.task.as_deref().into_iter().chain(decision.reaches_only());
        let own: Vec<&Vec<Repo>> = tasks.map(|id| self.0.get(id)).collect::<Option<_>>()?;
        let reach = match decision.reach.as_ref().map(Reach::level) {
            Some(Level::Repository(repo)) => Some(repo),
            _ => None,
        };
        Some(own.into_iter().flatten().chain(reach).cloned().collect())
    }
}

/// Whether `decision` was recorded in `task` or holds for it alone.
fn concerns(decision: &Decision, task: &TaskId) -> bool {
    decision.task.as_deref() == Some(task.as_str()) || decision.reaches_only() == Some(task.as_str())
}

impl Reader {
    /// `decision` as the page shows it, replaced by `by`.
    fn said(&self, decision: &Decision, by: Option<&Decision>, repos: &[Repo]) -> OwnerSaid {
        OwnerSaid {
            id: decision.id,
            day: decision.said.day(),
            task: decision.task.as_deref().and_then(|task| task.parse().ok()),
            words: self.line(&decision.words, repos),
            settles: self.line(&decision.settles, repos),
            replaced_by: by.map(|by| by.id),
        }
    }

    /// Whether any text of `decision`, which holds as `reach` says, names what the page never shows.
    pub(crate) fn hides(&self, decision: &Decision, reach: Option<&Reach>, repos: &[Repo]) -> bool {
        let Decision {
            id,
            words,
            settles,
            task,
            source,
            supersedes,
            asked,
            at: _,
            said: _,
            reach: _,
        } = decision;
        let level = match reach.map(Reach::level) {
            Some(Level::Task { task, rows }) => iter::once(task.to_string())
                .chain(rows.iter().map(ToString::to_string))
                .collect(),
            Some(level @ (Level::Repository(_) | Level::Project(_))) => vec![level.to_string()],
            Some(Level::Company) | None => Vec::new(),
        };
        let ended_by = match reach.map(Reach::ends) {
            Some(Ends::When(event)) => Some(event.as_str()),
            Some(Ends::Used | Ends::Rows | Ends::Task | Ends::On(_) | Ends::Replaced) | None => None,
        };
        let ids = [id.to_string(), source.to_string()].into_iter();
        let made: Vec<String> = ids.chain(supersedes.map(|id| id.to_string())).chain(level).collect();
        let texts = [words, settles].into_iter().map(String::as_str);
        let texts = texts.chain(task.as_deref()).chain(asked.as_deref()).chain(ended_by);
        self.screen.names(texts.chain(made.iter().map(String::as_str)), repos)
    }
}
