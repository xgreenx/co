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
    roster::Roster,
    store::{
        ReadStore,
        StoreError,
    },
    task::{
        LoadError,
        Task,
        Tasks as _,
    },
};

/// Which actions are over, as the tasks of a store tell.
pub struct Endings<'s> {
    store: &'s ReadStore,
    /// The plans read so far, by task.
    plans: BTreeMap<String, Arc<Plan>>,
    /// The changes that are merged or closed; none before one is asked for.
    settled: Option<BTreeSet<ChangeName>>,
}

impl<'s> Endings<'s> {
    /// Those that `store` tells.
    pub fn of(store: &'s ReadStore) -> Endings<'s> {
        Endings {
            store,
            plans: BTreeMap::new(),
            settled: None,
        }
    }

    /// Whether `action` is over: a row by its plan, what is done on a request by its merge or close. None where no task tells.
    pub fn is_over(&mut self, action: &Action) -> Result<Option<bool>, StoreError> {
        Ok(match &action.act {
            Act::Work(row) | Act::Draft { row, .. } => {
                let task = row.task.as_str();
                if !self.plans.contains_key(task) {
                    self.plans.insert(task.to_owned(), self.store.plan(task)?);
                }
                let plan = self.plans.get(task);
                let rows = plan.map(|plan| plan.named(&[&row.row]));
                let row = rows.and_then(|rows| rows.into_iter().next());
                row.map(|row| row.ended())
            }
            Act::Review { change, .. } | Act::Cover(change) => {
                Some(self.settled()?.contains(change))
            }
            Act::Agree(_) | Act::Look(_) | Act::Ask(_) | Act::Other { .. } => None,
        })
    }
}

impl Endings<'_> {
    /// The changes that are merged or closed, each by both of its names.
    fn settled(&mut self) -> Result<&BTreeSet<ChangeName>, StoreError> {
        let settled = match self.settled.take() {
            Some(settled) => settled,
            None => {
                let listing = self.store.tasks()?;
                let names = listing.tasks.iter().flat_map(|task| {
                    let changes = task.settled.keys();
                    let links =
                        changes.clone().filter_map(|change| task.shown_by(change));
                    let links = links.cloned().map(Into::into);
                    changes.cloned().chain(links)
                });
                names.collect()
            }
        };
        Ok(self.settled.insert(settled))
    }
}

impl Action {
    /// The task whose log holds what is said of it: that of its row, or the one that links its change. None for an answer that
    /// a role owes, and for a change that no task links.
    pub fn task(&self, store: &ReadStore) -> Result<Option<Arc<Task>>, LoadError> {
        let id = match &self.act {
            Act::Work(row) | Act::Look(row) | Act::Draft { row, .. } => {
                row.task.to_string()
            }
            Act::Agree(task) => task.to_string(),
            Act::Review { change, .. } | Act::Cover(change) => {
                let listing = store.tasks()?;
                let Some(task) = listing.task_of(&change.into()) else {
                    return Ok(None);
                };
                task.id.clone()
            }
            Act::Ask(_) | Act::Other { .. } => return Ok(None),
        };
        store.shared(&id).map(Some)
    }
}

impl NamedAction {
    /// Its key: of a row alone the work on it in the role of whoever took it last, else in the one that it is free for; of a
    /// change by its number, its request where one shows it. None for a row that nobody has and that is free for no role.
    pub fn key(
        self,
        store: &ReadStore,
        roster: &Roster,
    ) -> Result<Option<Action>, LoadError> {
        let row = match self {
            NamedAction::Key(Action {
                role,
                act: Act::Review { change, seat },
            }) => {
                let subject = (&change).into();
                let listing = store.tasks()?;
                let mut tasks = listing.tasks.iter();
                let link = tasks.find_map(|task| task.link_of(&subject));
                let change = link.map_or(change, Into::into);
                let act = Act::Review { change, seat };
                return Ok(Some(Action { role, act }));
            }
            NamedAction::Key(action) => return Ok(Some(action)),
            NamedAction::Row(row) => row,
        };
        let task = row.task.as_str();
        let taker = store
            .load(task)?
            .row_takes
            .get(&row.row)
            .and_then(|take| roster.member(&take.name))
            .map(|member| CompanyRoles::position_of(&member.role).to_owned());
        let plan = store.plan(task)?.named(&[&row.row]);
        let free = plan
            .first()
            .and_then(|row| row.free_for().map(str::to_owned));
        Ok(taker.or(free).map(|role| Action::work(role.as_str(), row)))
    }
}
