//! The plans of the tasks a record names, and how far their rows are.

mod named;

use std::collections::{BTreeMap, HashMap};

use co_core::{MemberName, Repo, TaskId};
use co_shown::Line;
use co_store::index::Index;
use co_store::store::ReadStore;
use co_store::task::{Task, TaskFile, Tasks as _};
use co_store::{Label, Outside, Plan, Row};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

pub(crate) use named::{Named, named, tasks};

use crate::reader::{Links as _, Reader};

/// A row of a task's plan.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskRow {
    /// Its task.
    pub task: TaskId,
    /// Its id.
    pub row: Line,
    /// How far it is.
    pub state: RowState,
}

/// How far a row is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RowState {
    /// Nobody works on it yet.
    Waiting,
    /// It is begun: a standing member holds it and it waits for no other row.
    Held,
    /// It is done.
    Done,
    /// It was given up.
    Dropped,
}

/// The plans of the tasks a record names.
#[derive(Default)]
pub(crate) struct Plans {
    /// Each one's; none where it cannot be read.
    read: BTreeMap<TaskId, Option<Planned>>,
    outside: Outside,
}

/// The rows of a task's plan.
pub(crate) struct Planned {
    /// They.
    pub(crate) rows: Vec<Row>,
    /// Those with something left to do.
    pub(crate) open: Vec<Row>,
}

impl Plans {
    /// The plans of `tasks`, each read once.
    pub(crate) fn of(store: &ReadStore, tasks: impl Iterator<Item = TaskId>) -> Plans {
        let mut plans = BTreeMap::new();
        for task in tasks {
            plans.entry(task).or_insert_with_key(|task| {
                let text = store.text(task.as_str(), TaskFile::Plan);
                text.inspect_err(|error| tracing::warn!(%task, %error, "co-page: a task's plan is not read"))
                    .ok()
                    .map(|text| Planned::from(&Plan::from(text.as_str())))
            });
        }
        Plans {
            read: plans,
            outside: Outside::default(),
        }
    }

    /// These with how the pull requests and the days stand that their rows and those of `own` name, by the logs of
    /// `index` at `now`.
    pub(crate) fn beside(self, own: &[Row], index: &Index, now: Timestamp) -> Plans {
        let rows = self.read.values().flatten().flat_map(|plan| &plan.rows);
        let tasks: Vec<&Task> = index.tasks().collect();
        let outside = Outside::of(rows.chain(own), &tasks, now);
        Plans { outside, ..self }
    }

    /// The plan of `task`, where it was read.
    pub(crate) fn get(&self, task: &TaskId) -> Option<&Planned> {
        self.read.get(task)?.as_ref()
    }

    /// How many cannot be read.
    pub(crate) fn unread(&self) -> usize {
        self.read.values().filter(|plan| plan.is_none()).count()
    }
}

impl Planned {
    /// The row `id` names: of two of one id the open one, as when a member takes it.
    pub(crate) fn row(&self, id: &str) -> Option<&Row> {
        self.open.iter().chain(&self.rows).find(|row| row.id() == id)
    }
}

impl From<&Plan> for Planned {
    fn from(plan: &Plan) -> Planned {
        Planned {
            rows: plan.rows(),
            open: plan.unfinished(),
        }
    }
}

/// The id the page gives each of `rows`, those of a plan: the first word of its label, with `~2` behind it for the second
/// row of that word.
pub(crate) fn ids(rows: &[Row]) -> Vec<String> {
    let mut met: HashMap<&str, usize> = HashMap::new();
    let id = |row| {
        let id = Row::id(row);
        let nth = met.entry(id).or_default();
        *nth += 1;
        match nth {
            1 => id.to_owned(),
            _ => format!("{id}~{nth}"),
        }
    };
    rows.iter().map(id).collect()
}

/// The repositories of each task whose log reads.
pub(crate) struct Places(BTreeMap<String, Vec<Repo>>);

impl Places {
    pub(crate) fn of(index: &Index) -> Places {
        Places(index.tasks().map(|task| (task.id.clone(), task.repos())).collect())
    }

    /// Those a bare `#7` in a text of `task` may mean: any where its log does not say which.
    pub(crate) fn repos(&self, task: &str) -> Vec<Repo> {
        let known = self.0.get(task).cloned();
        known.unwrap_or_else(|| self.0.values().flatten().cloned().collect())
    }
}

impl Reader {
    /// The parts of the label of `row`; none where the page may not show all of it.
    pub(crate) fn label(&self, row: &Row, repos: &[Repo]) -> Option<Label> {
        self.line(&row.label, repos)?;
        Some(Label::from(row.label.as_str()))
    }

    /// How far `row` is, `own` the rows of its plan and `plans` those of the tasks it may name.
    pub(crate) fn row_state(&self, row: &Row, own: &[Row], plans: &Plans) -> RowState {
        // Behind `done` the plan often writes how it went, which leaves nothing to do.
        if row.done() || row.half_done() {
            return RowState::Done;
        }
        if row.closed() || row.half_closed() {
            return RowState::Dropped;
        }
        let waits = row.wait(own, |task| Some(plans.get(task)?.rows.as_slice()), &plans.outside);
        match waits.is_some() || self.owners(row).is_empty() {
            true => RowState::Waiting,
            false => RowState::Held,
        }
    }

    /// The standing members that own `row`.
    pub(crate) fn owners(&self, row: &Row) -> Vec<MemberName> {
        let standing = self.directory.staff.iter();
        let names = standing.filter_map(|member| self.directory.names.get(member));
        let owning = names.filter(|name| row.owned_by(name));
        owning.filter_map(|name| name.parse().ok()).collect()
    }
}
