//! One task or row put at a place in the orders, as a command of the manager's and a press of the owner's both write it.

use std::sync::Arc;

use co_core::{
    Refuses,
    TaskId,
};
use thiserror::Error;

use super::{
    Base,
    Change,
    OrderError,
    Orders,
    Placed,
    Stamp,
    Subtask,
};
use crate::{
    plan::Row,
    store::StoreError,
    task::{
        LoadError,
        Task,
        Tasks,
    },
};

/// What is put where. A place is counted from 0, and past the end it is the last.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Put {
    /// An open task among the open ones.
    Task {
        /// The task.
        task: TaskId,
        /// The place.
        at: usize,
    },
    /// An open row among those of its task.
    Row {
        /// The row.
        row: Subtask,
        /// The place.
        at: usize,
    },
    /// An open row at a place of its own among those of all tasks, whatever the place of its task. Of two rows set to one
    /// place the later one stands first.
    Set {
        /// The row.
        row: Subtask,
        /// The place.
        at: usize,
    },
    /// An open row back where the other orders put it.
    Unset {
        /// The row.
        row: Subtask,
    },
}

/// Why nothing was put anywhere.
#[derive(Debug, Error)]
pub enum PutError {
    /// The task is closed.
    #[error("{0} is closed; only an open task has an order")]
    Closed(TaskId),
    /// The plan has no such row open.
    #[error("{0} is no open row")]
    NoRow(Subtask),
    /// The row stands where the other orders put it.
    #[error("{0} has no place of its own")]
    NotSet(Subtask),
    /// The orders do not read, or another one stands than the one it was made from.
    #[error(transparent)]
    Order(#[from] OrderError),
    /// The task does not read.
    #[error(transparent)]
    Task(#[from] LoadError),
    /// A plan does not read.
    #[error(transparent)]
    Store(#[from] StoreError),
}

impl Refuses for PutError {}

/// Every open task with the rows of its plan.
pub struct Work(pub Vec<(Arc<Task>, Vec<Row>)>);

impl Work {
    /// That of `tasks`.
    pub fn of(tasks: &impl Tasks) -> Result<Work, StoreError> {
        let open = tasks.tasks()?.tasks.into_iter().filter(|task| task.open());
        let planned = open.map(|task| {
            let rows = tasks.plan(&task.id)?.rows();
            Ok((task, rows))
        });
        Ok(Work(planned.collect::<Result<_, StoreError>>()?))
    }

    /// Its open rows in the one order they are offered in.
    pub fn placed(&self, orders: &Orders) -> Vec<Placed<Subtask>> {
        orders.placed_all(self.0.iter().map(|(task, rows)| (&**task, rows.clone())))
    }
}

impl Put {
    /// The task it is about, or whose row.
    fn task(&self) -> &TaskId {
        match self {
            Put::Task { task, .. } => task,
            Put::Row { row, .. } | Put::Set { row, .. } | Put::Unset { row } => &row.task,
        }
    }

    /// The base of the order that it changes, of those that stand.
    pub fn stands(&self, orders: &Orders) -> Base {
        match self {
            Put::Task { .. } => orders.tasks.base,
            Put::Row { row, .. } => orders.of_task(&row.task).base,
            Put::Set { .. } | Put::Unset { .. } => orders.set.base,
        }
    }

    /// The line that puts it there in `orders`, those of `tasks`, written as `written` says. Refused for a closed task, for
    /// a row that is not open, and where the order that stands is another one than `written` was made from.
    pub fn change(
        self,
        tasks: &impl Tasks,
        orders: &Orders,
        written: Stamp,
    ) -> Result<Change, PutError> {
        let task = tasks.load(self.task().as_str())?;
        if !task.open() {
            return Err(PutError::Closed(self.task().clone()));
        }
        written.base.still(self.stands(orders))?;
        Ok(match self {
            Put::Task { task, at } => {
                let placed = orders.placed_tasks(tasks.tasks()?.iter());
                Change::Tasks {
                    written,
                    keys: Placed::put(&task, at, placed),
                }
            }
            Put::Row { row, at } => {
                let plan = tasks.plan(&task.id)?;
                let placed = Put::holding(
                    &row,
                    orders.placed_rows(&task, &row.task, plan.rows()),
                )?;
                Change::Subtasks {
                    written,
                    keys: Placed::put(&row, at, placed),
                    of: row.task,
                }
            }
            Put::Set { row, at } => {
                let all = Put::holding(&row, Work::of(tasks)?.placed(orders))?;
                Change::Set {
                    written,
                    keys: orders.set.put(&row, at, &all),
                }
            }
            Put::Unset { row } => {
                let all = Put::holding(&row, Work::of(tasks)?.placed(orders))?;
                if !orders.set.holds(&row) {
                    return Err(PutError::NotSet(row));
                }
                Change::Set {
                    written,
                    keys: orders.set.without(&row, &all),
                }
            }
        })
    }

    /// `placed`, which has to hold `row`.
    fn holding(
        row: &Subtask,
        placed: Vec<Placed<Subtask>>,
    ) -> Result<Vec<Placed<Subtask>>, PutError> {
        match placed.iter().any(|one| one.key == *row) {
            true => Ok(placed),
            false => Err(PutError::NoRow(row.clone())),
        }
    }
}
