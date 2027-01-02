//! The plans of the tasks a record names, and how far their rows are.

mod named;

use std::{
    collections::{
        BTreeMap,
        HashMap,
    },
    sync::Arc,
};

use co_core::{
    Build,
    MemberName,
    Refusal,
    Repo,
    Routing,
    TaskId,
};
use co_ledger::decisions::OrderWords;
use co_messages::members::KeptStaff;
use co_shown::Line;
use co_store::{
    Label,
    Needed,
    Plan,
    Row,
    RowState,
    Stands,
    Waits,
    index::Index,
    raised::{
        TaskQuestions,
        TellsQuestions,
    },
    store::ReadStore,
    task::{
        Task,
        Tasks as _,
    },
};
use serde::{
    Deserialize,
    Serialize,
};

pub(crate) use named::{
    Named,
    named,
    tasks,
};

use crate::{
    reader::{
        Links as _,
        Reader,
    },
    tasks::Stand,
};

/// A row of a task's plan.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskRow {
    /// Its task.
    pub task: TaskId,
    /// Its id.
    pub row: Line,
    /// How far it is.
    pub state: Progress,
}

/// How far a row is, as the page says it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Progress {
    /// Nobody works on it now: it waits, is on hold, or nobody took it.
    Waiting,
    /// A member took it and works on it, its review included.
    Held,
    /// It is done.
    Done,
    /// It was given up.
    Dropped,
}

impl From<RowState<'_>> for Progress {
    fn from(state: RowState<'_>) -> Progress {
        match state {
            RowState::Done => Progress::Done,
            RowState::Dropped => Progress::Dropped,
            RowState::Taken(_) | RowState::InReview { .. } => Progress::Held,
            RowState::Held(_) | RowState::Waits { .. } | RowState::Ready(_) => {
                Progress::Waiting
            }
        }
    }
}

/// The rows of the open tasks, by which the page says how far a row is.
pub(crate) struct RowsNow(Waits);

impl RowsNow {
    /// That of the tasks whose logs `staff` keeps, with their questions as `questions` tells them and the settings of `build`.
    /// An open plan that cannot be read has no rows here.
    pub(crate) fn of(
        store: &ReadStore,
        staff: &KeptStaff,
        questions: &dyn TellsQuestions,
        build: &Build,
    ) -> Result<RowsNow, Refusal> {
        // The questions have a lock of their own, and the plans are files: both are read once the staff is free again.
        let (ids, tasks) = staff.read(|index, _| (index.ids(), index.shared()))?;
        RowsNow::told(store, &tasks, &questions.of(&ids)?, build)
    }

    /// That of `tasks`, with their questions as `told` tells them and the settings of `build`. An open plan that
    /// cannot be read has no rows here.
    pub(crate) fn told(
        store: &ReadStore,
        tasks: &[Arc<Task>],
        told: &TaskQuestions,
        build: &Build,
    ) -> Result<RowsNow, Refusal> {
        let plan = |task: &str| {
            let plan = store.plan(task);
            Ok(plan
                .inspect_err(|error| tracing::warn!(%task, %error, "co-page: a task's plan is not read"))
                .unwrap_or_default())
        };
        let word = OrderWords::read(
            Routing::load(build).map_err(Refusal::of)?.asks_word,
            build,
            store,
            store.now(),
        )
        .map_err(Refusal::of)?;
        Ok(RowsNow(Waits::of(tasks, plan, told, &word)?))
    }

    /// How far `row` of `task` is. Nobody works on a row that a closed task left without an end.
    pub(crate) fn progress(&self, task: &TaskId, row: &Row) -> Progress {
        if self.0.rows(task.as_str()).is_empty() {
            return RowState::ended(row).map_or(Progress::Waiting, Progress::from);
        }
        self.0.state(task.as_str(), row).into()
    }

    /// The rows of the open task `task`.
    pub(crate) fn rows(&self, task: &str) -> &[Row] {
        self.0.rows(task)
    }

    /// What `row` of the open `task` waits for that has not come.
    pub(crate) fn awaited(&self, task: &TaskId, row: &Row) -> Vec<Needed> {
        let mut needed = self.0.needed(task.as_str(), row);
        needed.retain(|one| one.stands != Stands::Done);
        needed
    }

    /// Whether `row` of the open `task` rests until the owner is asked about a point of theirs, or until the word on their orders
    /// behind it is whole.
    pub(crate) fn rests(&self, task: &TaskId, row: &Row) -> bool {
        let task = task.as_str();
        self.0.rests(task, row).is_some() || self.0.lacks(task, row).is_some()
    }

    /// Where `row`, an open one of the open `task`, stands.
    pub(crate) fn stand(&self, task: &TaskId, row: &Row) -> Stand {
        self.0.state(task.as_str(), row).into()
    }
}

/// The plans of the tasks a record names, each none where it cannot be read.
pub(crate) struct Plans(BTreeMap<TaskId, Option<Planned>>);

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
                let plan = store.plan(task.as_str());
                plan.inspect_err(|error| tracing::warn!(%task, %error, "co-page: a task's plan is not read"))
                    .ok()
                    .map(|plan| Planned::from(&*plan))
            });
        }
        Plans(plans)
    }

    /// The plan of `task`, where it was read.
    pub(crate) fn get(&self, task: &TaskId) -> Option<&Planned> {
        self.0.get(task)?.as_ref()
    }

    /// How many cannot be read.
    pub(crate) fn unread(&self) -> usize {
        self.0.values().filter(|plan| plan.is_none()).count()
    }
}

impl Planned {
    /// The row `id` names: of two of one id the open one, as when a member takes it.
    pub(crate) fn row(&self, id: &str) -> Option<&Row> {
        self.open
            .iter()
            .chain(&self.rows)
            .find(|row| row.id() == id)
    }
}

impl From<&Plan> for Planned {
    fn from(plan: &Plan) -> Planned {
        Planned {
            rows: plan.rows(),
            open: plan.open_rows(),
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
        Places(
            index
                .tasks()
                .map(|task| (task.id.clone(), task.repos()))
                .collect(),
        )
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

    /// The standing members that own `row`.
    pub(crate) fn owners(&self, row: &Row) -> Vec<MemberName> {
        let standing = self.directory.staff.keys();
        let names = standing.filter_map(|member| self.directory.names.get(member));
        let owning = names.filter(|name| row.owned_by(name));
        owning.filter_map(|name| name.parse().ok()).collect()
    }
}
