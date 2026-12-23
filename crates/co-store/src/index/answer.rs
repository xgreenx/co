//! The daemon's answers to `store.lookup`, from the index it keeps current as the task logs change.

use std::sync::{Arc, PoisonError, RwLock};

use co_core::daemon::Serves;
use co_core::{IdError, MANAGER, MemberName, TaskId};

use super::{Index, IndexError};
use crate::lookup::{Found, Lookup, LookupRoute, Membership};
use crate::store::{Store, StoreError};
use crate::task::Task;

/// The kinds of id a task log cites: `P-`, `D-`, `M-` and `T-`.
const CITED: [char; 4] = ['P', 'D', 'M', 'T'];

impl Index {
    /// The answer to `lookup`.
    pub fn answer(&self, store: &Store, lookup: &Lookup) -> Result<Found, IndexError> {
        Ok(match lookup {
            Lookup::TaskOf(pr) => Found::Task(self.task_of(&pr.to_string())?.map(TaskId::try_from).transpose()?),
            Lookup::Holders(role) => {
                let mut names: Vec<MemberName> = Vec::new();
                for holder in self.holders(role) {
                    let name = match holder.name {
                        Some(name) if !name.is_empty() => name.parse().or_else(|_| holder.member.parse()),
                        _ if role == MANAGER => MANAGER.parse(),
                        _ => {
                            tracing::warn!(task = holder.task, member = holder.member, role = %role,
                                "co_store::index::answer: a holder with no name is left out of the role's holders");
                            continue;
                        }
                    };
                    match name {
                        Ok(name) if !names.contains(&name) => names.push(name),
                        Ok(_) => {}
                        Err(error) => tracing::warn!(task = holder.task, member = holder.member, role = %role, %error,
                            "co_store::index::answer: a holder whose session is no name is left out of the role's holders"),
                    }
                }
                Found::Members(names)
            }
            Lookup::Citing(subject) => {
                let cited = subject.split_once('-').is_some_and(|(kind, digits)| {
                    kind.len() == 1
                        && kind.starts_with(CITED)
                        && !digits.is_empty()
                        && digits.bytes().all(|b| b.is_ascii_digit())
                });
                if !cited {
                    return Err(IndexError::NoId(subject.clone()));
                }
                Found::Tasks(self.citing(subject).map(TaskId::try_from).collect::<Result<_, _>>()?)
            }
            Lookup::Memberships(name) => Found::Memberships(
                self.memberships(store, name.as_str())?
                    .into_iter()
                    .map(|(task, role)| {
                        Ok(Membership {
                            task: task.try_into()?,
                            role: role.to_owned(),
                        })
                    })
                    .collect::<Result<_, IndexError>>()?,
            ),
        })
    }
}

impl TryFrom<&Task> for TaskId {
    type Error = IdError;

    fn try_from(task: &Task) -> Result<TaskId, IdError> {
        task.id.parse()
    }
}

/// The daemon's handler of `store.lookup`: the store and the index it keeps current.
pub struct Lookups {
    store: Arc<Store>,
    index: RwLock<Index>,
}

impl Lookups {
    /// Every task of `store` folded into a new index.
    pub fn new(store: Arc<Store>) -> Result<Lookups, StoreError> {
        let index = RwLock::new(Index::of(&store)?);
        Ok(Lookups { store, index })
    }

    /// Takes the index current with `task`'s log, which the daemon saw change.
    pub fn changed(&self, task: &TaskId) -> Result<(), StoreError> {
        self.healed()?;
        self.index
            .write()
            .unwrap_or_else(PoisonError::into_inner)
            .update(&self.store, task.as_str())
    }

    /// The answer to `lookup` from the index as it stands.
    pub fn answer(&self, lookup: &Lookup) -> Result<Found, IndexError> {
        self.healed()?;
        self.index
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .answer(&self.store, lookup)
    }

    /// The index folded again from every log when an update panicked holding it: the update takes the task out while
    /// it reads, so the index it left may lack that task.
    fn healed(&self) -> Result<(), StoreError> {
        if self.index.is_poisoned() {
            let mut index = self.index.write().unwrap_or_else(PoisonError::into_inner);
            *index = Index::of(&self.store)?;
            self.index.clear_poison();
        }
        Ok(())
    }
}

impl Serves for Lookups {
    type Route = LookupRoute;
    type Error = IndexError;

    fn serve(&self, lookup: Lookup) -> Result<Found, IndexError> {
        self.answer(&lookup)
    }
}
