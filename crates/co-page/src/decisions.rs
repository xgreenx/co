//! `page.decisions`: every decision of the owner, and what replaced it.

use std::collections::{BTreeSet, HashMap};
use std::iter;
use std::sync::Arc;

use co_core::daemon::{Route, Serves};
use co_core::{Build, DecisionId, Refusal, Repo, TaskId};
use co_ledger::decisions::{Decision, Ends, Ledger, Level, Reach};
use co_ledger::{Day, Projects};
use co_messages::members::KeptStaff;
use co_shown::{Line, Screens};
use co_store::index::Index;
use co_store::store::ReadStore;
use co_store::task::Task;
use serde::{Deserialize, Serialize};

use crate::plans::Plans;
use crate::reader::{Links as _, Reader};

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
    /// How many of those asked for are missing, since the log of a task that they or their replacement name cannot be
    /// read.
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
    /// The rows of the asked task it holds for alone, less those the page never shows. None for one of the whole task,
    /// and where no task is asked for.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rows: Vec<Line>,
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
    pub store: Arc<ReadStore>,
    /// The tasks.
    pub staff: Arc<KeptStaff>,
    /// Where each ask gets the judge of what it answers.
    pub screens: Arc<dyn Screens>,
    /// The company's settings, for the repositories of a project.
    pub build: Build,
}

impl Serves for EveryDecision {
    type Route = DecisionsRoute;
    type Error = Refusal;

    /// The decisions of the ask. One that names what the list holds is missing, and so is one that such a decision
    /// replaced: it would stand as one that holds.
    fn serve(&self, ask: Ask) -> Result<Decisions, Refusal> {
        let reader = Reader::of(&self.staff, &*self.screens)?;
        let ledger = Ledger::of(&*self.store)?;
        let projects = Projects::of(&self.build)?;
        let plans = Plans::of(&self.store, ask.task.iter().cloned());
        self.staff.read(|index, _| {
            let places = Places::of(index, projects);
            let asked: Vec<(&Decision, Option<&Decision>)> = ledger
                .history()
                .into_iter()
                .filter(|(decision, _)| ask.task.as_ref().is_none_or(|task| decision.concerns(task)))
                .collect();
            let reads = |decision: &Decision| places.of_decision(decision).is_some();
            let held = |decision: &Decision| {
                let repos = places.of_decision(decision).unwrap_or_default();
                reader.hides(decision, decision.reach.as_ref(), &repos)
            };
            let mut shown = asked
                .iter()
                .filter(|(decision, _)| ask.before.is_none_or(|before| decision.id < before))
                .filter(|(decision, by)| !held(decision) && by.is_none_or(|by| reads(by) && !held(by)))
                .filter_map(|(decision, by)| {
                    let mut said = reader.said(decision, *by, &places.of_decision(decision)?);
                    if let Some(task) = &ask.task {
                        let repos = places.of_task(task.as_str()).unwrap_or_default();
                        said.rows = reader.rows_of(decision, task, plans.get(task), repos)?;
                    }
                    Some(said)
                });
            let decisions: Vec<OwnerSaid> = shown.by_ref().take(DecisionsRoute::MOST).collect();
            let next = shown.next().and(decisions.last()).map(|last| last.id);
            let unread = asked
                .iter()
                .filter(|(decision, by)| !reads(decision) || by.is_some_and(|by| !reads(by)))
                .filter(|(decision, by)| !held(decision) && !by.is_some_and(held));
            Decisions {
                decisions,
                next,
                unread: unread.count(),
            }
        })
    }
}

/// Where the pull requests lie that a decision's texts name by a bare number.
pub(crate) struct Places {
    /// The repositories of each task whose log reads.
    tasks: HashMap<String, Vec<Repo>>,
    /// Those and the repositories of every pull request a task links.
    known: BTreeSet<Repo>,
    projects: Projects,
}

impl Places {
    /// Those of the tasks of `index`, and of the projects `projects`.
    pub(crate) fn of(index: &Index, projects: Projects) -> Places {
        let tasks: HashMap<String, Vec<Repo>> = index.tasks().map(|task| (task.id.clone(), task.repos())).collect();
        let linked = index.tasks().flat_map(Task::requests).map(|pr| pr.repo.clone());
        let known = tasks.values().flatten().cloned().chain(linked).collect();
        Places { tasks, known, projects }
    }

    /// The repositories of `task`; none where its log does not read.
    pub(crate) fn of_task(&self, task: &str) -> Option<&[Repo]> {
        self.tasks.get(task).map(Vec::as_slice)
    }

    /// The repositories of the tasks `decision` was recorded in, holds for and is quoted from, and those of the
    /// repository or project it holds for: a bare `#7` in its texts is a pull request of one of them. None where one of
    /// the tasks does not read.
    pub(crate) fn of_decision(&self, decision: &Decision) -> Option<Vec<Repo>> {
        let tasks = decision.task.as_deref().into_iter().chain(decision.reaches_only());
        let tasks = tasks.chain(decision.source.task());
        let mut places: Vec<Repo> = Vec::new();
        for task in tasks {
            places.extend_from_slice(self.of_task(task)?);
        }
        match decision.reach.as_ref().map(Reach::level) {
            Some(Level::Repository(repo)) => places.push(repo.clone()),
            Some(Level::Project(project)) => {
                let part = |repo: &&Repo| self.projects.of_repo(repo).any(|name| name == project);
                places.extend(self.known.iter().filter(part).cloned());
            }
            Some(Level::Task { .. } | Level::Company) | None => {}
        }
        Some(places)
    }
}

impl Reader {
    /// `decision` as the page shows it, replaced by `by`.
    fn said(&self, decision: &Decision, by: Option<&Decision>, repos: &[Repo]) -> OwnerSaid {
        OwnerSaid {
            id: decision.id,
            day: decision.said.day(),
            task: decision.task.as_deref().and_then(|task| task.parse().ok()),
            rows: Vec::new(),
            words: self.line(&decision.words, repos),
            settles: self.line(&decision.settles, repos),
            replaced_by: by.map(|by| by.id),
        }
    }

    /// The repositories of `decision`; none where the page may not show it, or the log of a task it names does not read.
    pub(crate) fn repos_of(&self, decision: &Decision, places: &Places) -> Option<Vec<Repo>> {
        let repos = places.of_decision(decision)?;
        let hides = self.hides(decision, decision.reach.as_ref(), &repos);
        (!hides).then_some(repos)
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
            keeps,
            word,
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
        let texts = texts
            .chain(task.as_deref())
            .chain(asked.as_deref())
            .chain(keeps.as_deref())
            .chain(word.as_ref().map(|word| word.sentence.as_str()))
            .chain(ended_by);
        self.screen.names(texts.chain(made.iter().map(String::as_str)), repos)
    }
}
