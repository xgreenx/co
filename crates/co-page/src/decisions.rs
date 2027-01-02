//! `page.decisions`: every decision of the owner, and what replaced it.

use std::{
    collections::{
        BTreeSet,
        HashMap,
        HashSet,
    },
    iter,
    sync::Arc,
};

use co_core::{
    Build,
    DecisionId,
    Refusal,
    Repo,
    TaskId,
    daemon::{
        Route,
        Serves,
    },
};
use co_ledger::{
    Day,
    Projects,
    decisions::{
        Decision,
        Ends,
        KeptLedger,
        Level,
        OwnerAsked,
        Reach,
        Wanted,
    },
};
use co_messages::members::KeptStaff;
use co_shown::{
    Line,
    Screens,
};
use co_store::index::Index;
use serde::{
    Deserialize,
    Serialize,
};

use crate::reader::{
    Links as _,
    Reader,
};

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
    /// The owner's words, cut where they are long.
    pub words: Option<Line>,
    /// The line it settles.
    pub settles: Option<Line>,
    /// The decision that replaced it.
    pub replaced_by: Option<DecisionId>,
}

/// The `page.decisions` route's handler.
pub struct EveryDecision {
    /// The decisions.
    pub ledger: Arc<KeptLedger>,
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
        let ledger = self.ledger.read()?.ledger;
        let projects = Projects::of(&self.build)?;
        self.staff.read(|index, _| {
            let places = Places::of(index, projects);
            let asked: Vec<(&Decision, Option<&Decision>)> = ledger
                .history()
                .into_iter()
                .filter(|(decision, _)| {
                    ask.task.as_ref().is_none_or(|task| decision.concerns(task))
                })
                .collect();
            let reads = |decision: &Decision| places.of_decision(decision).is_some();
            let held = |decision: &Decision| {
                let repos = places.of_decision(decision).unwrap_or_default();
                reader.hides(decision, decision.reach.as_ref(), &repos)
            };
            let mut shown = asked
                .iter()
                .filter(|(decision, _)| {
                    ask.before.is_none_or(|before| decision.id < before)
                })
                .filter(|(decision, by)| {
                    !held(decision) && by.is_none_or(|by| reads(by) && !held(by))
                })
                .filter_map(|(decision, by)| {
                    Some(reader.said(decision, *by, &places.of_decision(decision)?))
                });
            let decisions: Vec<OwnerSaid> =
                shown.by_ref().take(DecisionsRoute::MOST).collect();
            let next = shown.next().and(decisions.last()).map(|last| last.id);
            let unread = asked
                .iter()
                .filter(|(decision, by)| {
                    !reads(decision) || by.is_some_and(|by| !reads(by))
                })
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
        let tasks: HashMap<String, Vec<Repo>> = index
            .tasks()
            .map(|task| (task.id.clone(), task.repos()))
            .collect();
        let linked = index.tasks().flat_map(|task| &task.pr_repos);
        let known: HashSet<&Repo> = tasks.values().flatten().chain(linked).collect();
        let known = known.into_iter().cloned().collect();
        Places {
            tasks,
            known,
            projects,
        }
    }

    /// The project of each repository.
    pub(crate) fn projects(&self) -> &Projects {
        &self.projects
    }

    /// The repositories of `task`; none where its log does not read.
    pub(crate) fn of_task(&self, task: &str) -> Option<&[Repo]> {
        self.tasks.get(task).map(Vec::as_slice)
    }

    /// The repositories of the tasks `decision` was recorded in, holds for and is quoted from, and those of the
    /// repository or project it holds for: a bare `#7` in its texts is a pull request of one of them. None where one of
    /// the tasks does not read.
    pub(crate) fn of_decision(&self, decision: &Decision) -> Option<Vec<Repo>> {
        let tasks = decision
            .task
            .as_deref()
            .into_iter()
            .chain(decision.reaches_only());
        let tasks = tasks.chain(decision.source.task());
        let mut places: Vec<Repo> = Vec::new();
        for task in tasks {
            places.extend_from_slice(self.of_task(task)?);
        }
        match decision.reach.as_ref().map(Reach::level) {
            Some(Level::Repository(repo)) => places.push(repo.clone()),
            Some(Level::Project(project)) => {
                let part = |repo: &&Repo| {
                    self.projects.of_repo(repo).any(|name| name == project)
                };
                places.extend(self.known.iter().filter(part).cloned());
            }
            Some(Level::Task { .. } | Level::Company) | None => {}
        }
        Some(places)
    }
}

impl Reader {
    /// `decision` as the page shows it, replaced by `by`.
    fn said(
        &self,
        decision: &Decision,
        by: Option<&Decision>,
        repos: &[Repo],
    ) -> OwnerSaid {
        OwnerSaid {
            id: decision.id,
            day: decision.said.day(),
            task: decision.task.as_deref().and_then(|task| task.parse().ok()),
            words: self.line(&decision.words, repos),
            settles: self.line(&decision.settles, repos),
            replaced_by: by.map(|by| by.id),
        }
    }

    /// The repositories of `decision`; none where the page may not show it, or the log of a task it names does not read.
    pub(crate) fn repos_of(
        &self,
        decision: &Decision,
        places: &Places,
    ) -> Option<Vec<Repo>> {
        let repos = places.of_decision(decision)?;
        let hides = self.hides(decision, decision.reach.as_ref(), &repos);
        (!hides).then_some(repos)
    }

    /// What we had asked before a decision in `repos`; none where the page may not show its text or the task that it was asked for.
    pub(crate) fn asked(&self, asked: &OwnerAsked, repos: &[Repo]) -> Option<Line> {
        let task = asked.task.iter().map(TaskId::as_str);
        let hides = self.screen.names(task, repos);
        self.line(&asked.text, repos).filter(|_| !hides)
    }

    /// Whether any text of `decision`, which holds as `reach` says, names what the page never shows.
    pub(crate) fn hides(
        &self,
        decision: &Decision,
        reach: Option<&Reach>,
        repos: &[Repo],
    ) -> bool {
        let Decision {
            id,
            words,
            settles,
            task,
            source,
            supersedes,
            asked,
            keeps,
            wanted,
            word,
            at: _,
            by: _,
            said: _,
            reach: _,
            // The page shows no point.
            parts: _,
            named: _,
            message: _,
            // What shows it beside the words judges it by [`Reader::asked`].
            question: _,
            owes_word: _,
        } = decision;
        let level = match reach.map(Reach::level) {
            Some(Level::Task { task, rows }) => iter::once(task.to_string())
                .chain(rows.iter().map(ToString::to_string))
                .collect(),
            Some(level @ (Level::Repository(_) | Level::Project(_))) => {
                vec![level.to_string()]
            }
            Some(Level::Company) | None => Vec::new(),
        };
        let ended_by = match reach.map(Reach::ends) {
            Some(Ends::When(event)) => Some(event.as_str()),
            Some(Ends::Used | Ends::Rows | Ends::Task | Ends::On(_) | Ends::Replaced)
            | None => None,
        };
        let ids = [id.to_string(), source.to_string()].into_iter();
        let features = match wanted {
            Some(Wanted::Features(features)) => {
                features.iter().map(ToString::to_string).collect()
            }
            Some(Wanted::Nothing | Wanted::Unsaid) | None => Vec::new(),
        };
        let made: Vec<String> = ids
            .chain(supersedes.map(|id| id.to_string()))
            .chain(level)
            .chain(features)
            .collect();
        let texts = [words, settles].into_iter().map(String::as_str);
        let texts = texts
            .chain(task.as_deref())
            .chain(asked.as_deref())
            .chain(keeps.as_deref())
            .chain(word.as_ref().map(|word| word.sentence.as_str()))
            .chain(ended_by);
        self.screen
            .names(texts.chain(made.iter().map(String::as_str)), repos)
    }
}
