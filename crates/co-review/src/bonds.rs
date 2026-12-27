//! The rows of different repositories that do one thing together: what a plan may say of them, and both ends of each.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fmt,
    sync::Arc,
};

use co_core::{
    Refusal,
    TaskId,
};
use co_store::{
    Plan,
    Row,
    order::Subtask,
    store::{
        ReadStore,
        Write,
    },
    task::{
        Task,
        Tasks as _,
    },
};

use crate::{
    company::{
        Company,
        CompanyError,
    },
    plan::{
        HandFile,
        Planned,
        Rewrite,
    },
};

/// The other end of what a row shares.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bond {
    /// The other row.
    pub with: Subtask,
    /// What both hold to.
    pub what: String,
    /// No plan has the other row any more: it went, or has another id.
    pub gone: bool,
}

impl fmt::Display for Bond {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "shares {} with {}", self.what, self.with)?;
        match self.gone {
            true => f.write_str(", which no plan has now: mend its cell `shares`"),
            false => Ok(()),
        }
    }
}

/// The bonds of a task's rows by the row's id, whichever end names them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Bonds(BTreeMap<String, Vec<Bond>>);

impl Bonds {
    /// Those of `row`.
    pub fn of(&self, row: &str) -> &[Bond] {
        self.0.get(row).map_or(&[], Vec::as_slice)
    }

    fn add(&mut self, row: String, bond: Bond) {
        let held = self.0.entry(row).or_default();
        if !held.contains(&bond) {
            held.push(bond);
        }
    }
}

/// Why a row's `shares` cell does not stand.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Unbound {
    /// It names its own row.
    Itself,
    /// The texts of the other row's task stay with its members, so nothing is said of what its plan holds.
    Closed,
    /// No plan has the row it names.
    Nowhere,
    /// Both rows work in this repository alone, where one request can hold them.
    Together(String),
}

impl fmt::Display for Unbound {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Unbound::Itself => f.write_str("which is the row itself"),
            Unbound::Closed => {
                f.write_str("which is of a task whose texts stay with its members")
            }
            Unbound::Nowhere => f.write_str("which no plan has"),
            Unbound::Together(repo) => write!(
                f,
                "which works in {repo} too: `shares` is for rows of two repositories, and `after` says an order"
            ),
        }
    }
}

/// A row and the task whose plan has it.
struct End<'e> {
    task: &'e Task,
    row: &'e Row,
}

impl End<'_> {
    /// The repositories it works in, in lower case.
    fn repos(&self) -> BTreeSet<String> {
        let repos = self.row.repos_in(&self.task.repos).into_iter();
        repos.map(|repo| repo.to_lowercase()).collect()
    }

    /// The one repository in which both this row and `other` work; none where either works in another too.
    fn only_with(&self, other: &End<'_>) -> Option<String> {
        let mut own = self.repos();
        (own.len() == 1 && own == other.repos())
            .then(|| own.pop_first())
            .flatten()
    }
}

impl<S: AsRef<ReadStore>> Company<'_, S> {
    /// The bonds of the rows of `task`, by the `shares` cells of its plan and of every other open task's. A dropped row has
    /// none, one that no plan has is named as gone, and the rows of another task whose texts stay with its members are passed
    /// over.
    pub fn bonds_of(&self, task: &TaskId) -> Result<Bonds, CompanyError> {
        self.bonds_among(&self.store.as_ref().tasks()?.tasks, task)
    }

    /// [`Company::bonds_of`], where `tasks` are all.
    fn bonds_among(
        &self,
        tasks: &[Arc<Task>],
        task: &TaskId,
    ) -> Result<Bonds, CompanyError> {
        let store = self.store.as_ref();
        let closed = self.build.closed_tasks()?;
        let mut plans: BTreeMap<TaskId, Arc<Plan>> = BTreeMap::new();
        for one in tasks {
            let own = one.id == task.as_str();
            if !own && (!one.open() || closed.named(&one.id).is_some()) {
                continue;
            }
            if let Ok(of) = one.id.parse() {
                plans.insert(of, store.plan(&one.id)?);
            }
        }
        let mut shared = Vec::new();
        for (of, plan) in &plans {
            for row in plan.every().iter().filter(|row| !row.dropped()) {
                for share in row.shares.iter().flatten() {
                    let other = share.with(of);
                    if of == task || other.task == *task {
                        let one = Subtask {
                            task: of.clone(),
                            row: row.id().to_owned(),
                        };
                        shared.push((one, other, share.what.clone()));
                    }
                }
            }
        }
        let mut bonds = Bonds::default();
        for (one, other, what) in shared {
            let gone =
                if other.task != *task && closed.named(other.task.as_str()).is_some() {
                    // What that task's plan holds stays with its members.
                    false
                } else {
                    // The other row may be of a task that ended.
                    let plan = match plans.get(&other.task) {
                        Some(plan) => Arc::clone(plan),
                        None => store.plan(other.task.as_str())?,
                    };
                    let there = plan.every().iter().find(|row| row.id() == other.row);
                    if there.is_some_and(Row::dropped) {
                        continue;
                    }
                    there.is_none()
                };
            for (here, with) in [(&one, &other), (&other, &one)] {
                if here.task == *task {
                    let bond = Bond {
                        with: with.clone(),
                        what: what.clone(),
                        gone,
                    };
                    bonds.add(here.row.clone(), bond);
                }
            }
        }
        Ok(bonds)
    }

    /// The bonds of each row of `task`, one of `tasks`, that the write `planned` added or changed, a line each.
    pub fn bonds_told(
        &self,
        tasks: &[Arc<Task>],
        task: &TaskId,
        planned: &Planned,
    ) -> Result<Vec<String>, CompanyError> {
        if planned.file != HandFile::Plan {
            return Ok(Vec::new());
        }
        let bonds = self.bonds_among(tasks, task)?;
        let (before, after) = (
            Plan::from(planned.before.as_str()),
            Plan::from(planned.after.as_str()),
        );
        let changed = after
            .every()
            .iter()
            .filter(|row| !before.every().iter().any(|old| old.line == row.line));
        let told = changed.flat_map(|row| {
            let bonds = bonds.of(row.id()).iter();
            bonds.map(move |bond| format!("{task}/{} {bond}", row.id()))
        });
        Ok(told.collect())
    }
}

impl Company<'_> {
    /// Why the plan `rewrite` of `task` is not written for what its `shares` cells say: one that `write` adds or changes does
    /// not read, names a row that no plan has, one of a task whose texts stay with its members, or one that works in the same
    /// repository alone. A cell that stood is asked
    /// for the rows of this plan, which the write may take away.
    pub(crate) fn unbound(
        &self,
        write: &Write<'_>,
        rewrite: &Rewrite<'_>,
        task: &Task,
    ) -> Result<Option<Refusal>, CompanyError> {
        if rewrite.file != HandFile::Plan {
            return Ok(None);
        }
        let plan = Arc::new(Plan::from(rewrite.text));
        let held = Plan::from(write.text(&task.id, rewrite.file.file())?.as_str());
        let closed = self.build.closed_tasks()?;
        let mut faults = Vec::new();
        for row in plan.every().iter().filter(|row| row.unfinished()) {
            let stood = held.every().iter().any(|old| old.line == row.line);
            let shares = match &row.shares {
                Ok(shares) => shares,
                Err(_) if stood => continue,
                Err(fault) => {
                    faults.push(format!("- {}: {fault}", row.id()));
                    continue;
                }
            };
            for share in shares {
                let other = share.with(rewrite.task_id);
                let own = other.task == *rewrite.task_id;
                if own && other.row == row.id() {
                    let itself = Unbound::Itself;
                    faults.push(format!("- {} shares with {other}, {itself}", row.id()));
                    continue;
                }
                if stood && !own {
                    continue;
                }
                if !own && closed.named(other.task.as_str()).is_some() {
                    let closed = Unbound::Closed;
                    faults.push(format!("- {} shares with {other}, {closed}", row.id()));
                    continue;
                }
                let there = match own {
                    true => Arc::clone(&plan),
                    false => self.store.as_ref().plan(other.task.as_str())?,
                };
                let found = there.every().iter().find(|one| one.id() == other.row);
                let fault = match found {
                    None => Some(Unbound::Nowhere),
                    Some(found) => {
                        let read;
                        let of = match own {
                            true => task,
                            false => {
                                read = write.load(other.task.as_str())?;
                                &read
                            }
                        };
                        let ends = [
                            End { task, row },
                            End {
                                task: of,
                                row: found,
                            },
                        ];
                        ends[0].only_with(&ends[1]).map(Unbound::Together)
                    }
                };
                if let Some(fault) = fault {
                    faults.push(format!("- {} shares with {other}, {fault}", row.id()));
                }
            }
        }
        Ok((!faults.is_empty()).then(|| {
            Refusal::new(format!(
                "a row's `shares` cell cannot stand as written.\n{}",
                faults.join("\n")
            ))
        }))
    }
}
