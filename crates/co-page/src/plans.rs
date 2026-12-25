//! The plans of the tasks a record names, and how far their rows are.

mod named;

use std::collections::{BTreeMap, HashMap};

use co_core::{MemberName, Refusal, Repo, TaskId};
use co_ledger::decisions::{Decision, RowName};
use co_messages::members::KeptStaff;
use co_shown::Line;
use co_store::index::Index;
use co_store::raised::TellsQuestions;
use co_store::store::ReadStore;
use co_store::task::{TaskFile, Tasks as _};
use co_store::{Label, Plan, Row, RowState, Waits};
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
            RowState::Held(_) | RowState::Waits { .. } | RowState::Ready(_) => Progress::Waiting,
        }
    }
}

/// The rows of the open tasks, by which the page says how far a row is.
pub(crate) struct RowsNow(Waits);

impl RowsNow {
    /// That of the tasks whose logs `staff` keeps, with their questions as `questions` tells them. An open plan that
    /// cannot be read has no rows here.
    pub(crate) fn of(store: &ReadStore, staff: &KeptStaff, questions: &dyn TellsQuestions) -> Result<RowsNow, Refusal> {
        // The questions have a lock of their own, and the plans are files: both are read once the staff is free again.
        let (ids, tasks) = staff.read(|index, _| (index.ids(), index.shared()))?;
        let told = questions.of(&ids)?;
        let text = |task: &str| {
            let text = store.text(task, TaskFile::Plan);
            Ok(text
                .inspect_err(|error| tracing::warn!(%task, %error, "co-page: a task's plan is not read"))
                .unwrap_or_default())
        };
        Ok(RowsNow(Waits::of(&tasks, text, store.now(), &told)?))
    }

    /// How far `row` of `task` is. Nobody works on a row that a closed task left without an end.
    pub(crate) fn progress(&self, task: &TaskId, row: &Row) -> Progress {
        if self.0.rows(task.as_str()).is_empty() {
            return RowState::ended(row).map_or(Progress::Waiting, Progress::from);
        }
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
                let text = store.text(task.as_str(), TaskFile::Plan);
                text.inspect_err(|error| tracing::warn!(%task, %error, "co-page: a task's plan is not read"))
                    .ok()
                    .map(|text| Planned::from(&Plan::from(text.as_str())))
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
    /// The row `name` of `task`, a task with the repositories `repos` and this `plan`. None where the page never shows
    /// it, and where the plan was not read.
    pub(crate) fn row_line(
        &self,
        name: &RowName,
        task: &TaskId,
        plan: Option<&Planned>,
        repos: &[Repo],
    ) -> Option<Line> {
        let shown = !self.hides_row(name, task, plan?, repos);
        shown.then(|| self.line(&name.to_string(), repos)).flatten()
    }

    /// The rows of `task` alone for which `decision` holds, less those the page never shows; none in the list for one
    /// of the whole task. None at all where the page shows none of its rows.
    pub(crate) fn rows_of(
        &self,
        decision: &Decision,
        task: &TaskId,
        plan: Option<&Planned>,
        repos: &[Repo],
    ) -> Option<Vec<Line>> {
        let rows = decision.rows_of(task);
        let shown: Vec<Line> = rows
            .iter()
            .filter_map(|row| self.row_line(row, task, plan, repos))
            .collect();
        (rows.is_empty() || !shown.is_empty()).then_some(shown)
    }

    /// Whether the page never shows the row `name` of `task`, a task with the repositories `repos` and this `plan`. It
    /// is judged as `page.rows` does, by all of its line beside the task; one the plan does not have, by its name.
    pub(crate) fn hides_row(&self, name: &RowName, task: &TaskId, plan: &Planned, repos: &[Repo]) -> bool {
        let named = plan.rows.iter().filter(|row| name.names(row));
        let lines: Vec<&str> = named.map(|row| row.line.as_str()).collect();
        let name = name.to_string();
        let texts = if lines.is_empty() { vec![name.as_str()] } else { lines };
        let mut texts = texts.into_iter();
        texts.any(|text| self.screen.names([task.as_str(), text], repos))
    }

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
