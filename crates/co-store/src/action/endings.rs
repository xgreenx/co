//! What the tasks of a store tell of actions: which one a person names, and whether it is over.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    sync::Arc,
};

use co_core::{
    ChangeName,
    CompanyRoles,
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
    task::Tasks as _,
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
