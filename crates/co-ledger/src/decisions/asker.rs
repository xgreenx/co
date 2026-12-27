//! Who asks `co recall`, and how a decision stands to them: how near its level is to their work, and whether it holds.

use std::collections::BTreeSet;

use co_core::{
    DecisionId,
    Repo,
};
use co_store::task::{
    Task,
    Tasks,
};

use super::{
    Decision,
    Hold,
    Ledger,
    Level,
    Moment,
};

use crate::projects::{
    ProjectName,
    Projects,
};

/// Who asks, at a moment, and their work.
pub struct Asker<'t, T: Tasks + ?Sized> {
    moment: Moment<'t, T>,
    work: Work,
}

/// Tasks, the repositories of those and the projects of these.
#[derive(Default)]
pub struct Work {
    tasks: BTreeSet<String>,
    repos: BTreeSet<Repo>,
    projects: BTreeSet<ProjectName>,
}

/// How near a decision's level is to the asker's work, the most local first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Nearness {
    /// One of their tasks.
    Task,
    /// A repository of their tasks.
    Repository,
    /// A project of those repositories.
    Project,
    /// Everybody.
    Company,
    /// Others' work, or a level nobody has named.
    Elsewhere,
}

/// Whether a record is a decision that holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum State {
    /// It is no decision of the ledger, or one nobody has sorted.
    Unknown,
    /// It holds.
    Holds,
    /// It is this decision, and over.
    Over(DecisionId),
}

/// How a decision stands to the asker.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Standing {
    /// Whether it holds.
    pub state: State,
    /// How near its level is.
    pub near: Nearness,
    /// Its level and why it is over, less what nobody has said.
    said: Vec<String>,
}

impl State {
    /// The decision that is over; none for any other record.
    pub(crate) fn over(self) -> Option<DecisionId> {
        match self {
            State::Over(id) => Some(id),
            State::Holds | State::Unknown => None,
        }
    }
}

impl Standing {
    /// `decision`'s line, and how it stands.
    pub(crate) fn line(&self, decision: &Decision) -> String {
        format!("{}{}", decision.line(), self.told())
    }

    /// How it stands, as it ends the decision's line; empty where there is nothing to say.
    pub(crate) fn told(&self) -> String {
        match self.said.is_empty() {
            true => String::new(),
            false => format!(" [{}]", self.said.join("; ")),
        }
    }
}

impl Work {
    /// The work of `tasks`, `projects` naming the project of each repository.
    pub fn of<'k>(
        tasks: impl IntoIterator<Item = &'k Task>,
        projects: &Projects,
    ) -> Work {
        let mut work = Work::default();
        for task in tasks {
            work.tasks.insert(task.id.clone());
            for repo in task
                .repos
                .iter()
                .filter_map(|repo| repo.parse::<Repo>().ok())
            {
                work.projects.extend(projects.of_repo(&repo).cloned());
                work.repos.insert(repo);
            }
        }
        work
    }

    /// Whether `level`, wider than a task, holds for it.
    pub fn within(&self, level: &Level) -> bool {
        matches!(
            self.near(level),
            Nearness::Repository | Nearness::Project | Nearness::Company
        )
    }

    /// How near `level` is to it.
    pub(crate) fn near(&self, level: &Level) -> Nearness {
        match level {
            Level::Task { task, .. } if self.tasks.contains(task.as_str()) => {
                Nearness::Task
            }
            Level::Repository(repo) if self.repos.contains(repo) => Nearness::Repository,
            Level::Project(name) if self.projects.contains(name) => Nearness::Project,
            Level::Company => Nearness::Company,
            Level::Task { .. } | Level::Repository(_) | Level::Project(_) => {
                Nearness::Elsewhere
            }
        }
    }
}

impl<'t, T: Tasks + ?Sized> Asker<'t, T> {
    /// The asker at `moment` whose tasks are `tasks`, `projects` naming the project of each repository.
    pub fn of<'k>(
        moment: Moment<'t, T>,
        tasks: impl IntoIterator<Item = &'k Task>,
        projects: &Projects,
    ) -> Self {
        Asker {
            moment,
            work: Work::of(tasks, projects),
        }
    }

    /// How `decision` of `ledger` stands.
    pub(crate) fn standing(&self, ledger: &Ledger, decision: &Decision) -> Standing {
        let level = decision.reach.as_ref().map(|reach| reach.level());
        let named = level.map(|level| match level {
            Level::Task { task, .. } => format!("{task} {level}"),
            Level::Repository(_) | Level::Project(_) | Level::Company => {
                level.to_string()
            }
        });
        let (state, over) = match ledger.hold(decision, &self.moment) {
            Hold::Over(why) => (State::Over(decision.id), Some(format!("over: {why}"))),
            Hold::Holds => (State::Holds, None),
            Hold::Unsorted => (State::Unknown, None),
        };
        Standing {
            state,
            near: level.map_or(Nearness::Elsewhere, |level| self.work.near(level)),
            said: named.into_iter().chain(over).collect(),
        }
    }
}
