//! What the tasks of a store tell of actions: which one a person names, and whether it is over.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    sync::Arc,
};

use co_core::{
    At,
    ChangeName,
    CompanyRoles,
    RoleKey,
};

use super::{
    Act,
    Action,
    NamedAction,
};
use crate::{
    Plan,
    Row,
    roster::Roster,
    store::{
        ReadStore,
        StoreError,
    },
    task::{
        Task,
        Tasks as _,
    },
};

/// Which actions are over, as the tasks of a store tell.
pub struct Endings<'s> {
    store: &'s ReadStore,
    /// The plans read so far, by task.
    plans: BTreeMap<String, Arc<Plan>>,
    /// What they tell of changes; none before one is asked for.
    changes: Option<Changes>,
}

/// What the tasks tell of changes.
struct Changes {
    /// Those that are merged or closed, each as a request shows it, else by its number.
    settled: BTreeSet<ChangeName>,
    /// The request that shows each number.
    links: BTreeMap<ChangeName, ChangeName>,
}

impl<'s> Endings<'s> {
    /// Those that `store` tells.
    pub fn of(store: &'s ReadStore) -> Endings<'s> {
        Endings {
            store,
            plans: BTreeMap::new(),
            changes: None,
        }
    }

    /// Whether a task tells that `action` is over: a row by its plan, what is done on a request by its merge or close.
    pub fn is_over(&mut self, action: &Action) -> Result<bool, StoreError> {
        Ok(match self.shown(action)?.act {
            Act::Work(row) | Act::Draft { row, .. } => {
                let task = row.task.as_str();
                if !self.plans.contains_key(task) {
                    self.plans.insert(task.to_owned(), self.store.plan(task)?);
                }
                let plan = self.plans.get(task);
                let rows = plan.map(|plan| plan.named(&[&row.row])).unwrap_or_default();
                // One that its plan has no more is over too.
                rows.first().is_none_or(Row::ended)
            }
            Act::Review { change, .. } | Act::Cover(change) => {
                self.changes()?.settled.contains(&change)
            }
            Act::Agree(_) | Act::Look(_) | Act::Ask(_) | Act::Other { .. } => false,
        })
    }

    /// `action` under its one name: a change has a number before a request shows it, and the link of that after.
    pub fn shown(&mut self, action: &Action) -> Result<Action, StoreError> {
        let mut shown = action.clone();
        if let Act::Review { change, .. } | Act::Cover(change) = &mut shown.act
            && let Some(link) = self.changes()?.links.get(change)
        {
            *change = link.clone();
        }
        Ok(shown)
    }

    /// Each name of `action`, the one that it is [`shown`](Endings::shown) under first: a message or a line of the staff log
    /// from before a request showed its change has the number.
    pub fn names(&mut self, action: &Action) -> Result<Vec<Action>, StoreError> {
        let shown = self.shown(action)?;
        let mut names = vec![shown.clone()];
        if let Some(change) = shown.act.change() {
            let links = self.changes()?.links.iter();
            let numbers = links.filter(|(_, link)| *link == change);
            names.extend(numbers.map(|(number, _)| {
                let mut named = shown.clone();
                if let Act::Review { change, .. } | Act::Cover(change) = &mut named.act {
                    *change = number.clone();
                }
                named
            }));
        }
        Ok(names)
    }

    /// Who speaks for each role on each change of `tasks` that is not over, by [`Task::reader_at`], as the session.
    pub fn judges(
        &mut self,
        tasks: &[Arc<Task>],
    ) -> Result<BTreeMap<Action, String>, StoreError> {
        let mut judges: BTreeMap<Action, (At, String)> = BTreeMap::new();
        for task in tasks {
            let mut judged: BTreeMap<(ChangeName, &RoleKey), At> = BTreeMap::new();
            for given in task.verdicts() {
                if let Some(change) = given.body.subject.of(task).first().change() {
                    judged.insert((change, &given.body.role), given.at);
                }
            }
            for ((change, role), at) in judged {
                let position = CompanyRoles::position_of(role.as_str());
                let review = self.shown(&Action::review(position, change.clone()))?;
                if self.is_over(&review)? {
                    continue;
                }
                let Some((reader, _)) = task.reader_at(&change, role, None) else {
                    continue;
                };
                let by = (at, reader.to_owned());
                let last = judges.entry(review).or_insert_with(|| by.clone());
                if last.0 <= by.0 {
                    *last = by;
                }
            }
        }
        Ok(judges.into_iter().map(|(on, (_, by))| (on, by)).collect())
    }

    fn changes(&mut self) -> Result<&Changes, StoreError> {
        let changes = match self.changes.take() {
            Some(changes) => changes,
            None => {
                let listing = self.store.tasks()?;
                let tasks = listing.tasks.iter();
                let links = tasks.clone().flat_map(|task| &task.shown);
                let links = links.map(|(link, number)| {
                    (ChangeName::Number(*number), ChangeName::from(link.clone()))
                });
                let links: BTreeMap<ChangeName, ChangeName> = links.collect();
                let settled = tasks.flat_map(|task| task.settled.keys());
                let settled =
                    settled.map(|change| links.get(change).unwrap_or(change).clone());
                Changes {
                    settled: settled.collect(),
                    links,
                }
            }
        };
        Ok(self.changes.insert(changes))
    }
}

impl NamedAction {
    /// The actions that it names: of a row alone the work on it in each role whose conversation was given that, as `roster`
    /// tells.
    pub fn all(
        &self,
        endings: &mut Endings<'_>,
        roster: &Roster,
    ) -> Result<Vec<Action>, StoreError> {
        Ok(match self {
            NamedAction::Key(action) => {
                let mut action = endings.shown(action)?;
                action.role = CompanyRoles::position_of(action.role.as_str()).into();
                vec![action]
            }
            NamedAction::Row(row) => {
                let work = |one: &&Action| matches!(&one.act, Act::Work(of) if of == row);
                roster.given().into_iter().filter(work).cloned().collect()
            }
        })
    }
}
