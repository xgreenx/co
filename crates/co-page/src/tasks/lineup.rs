//! Where each open task and each open row stands in the orders of the work.

use std::{
    collections::HashMap,
    hash::Hash,
    sync::Arc,
};

use co_core::{
    Build,
    Refusal,
    TaskId,
};
use co_store::{
    order::{
        Base,
        Orders,
        Placed,
        Places,
        Subtask,
    },
    raised::TaskQuestions,
    store::ReadStore,
    task::Task,
};

use crate::plans::RowsNow;

/// The place of a task or of a row in its order.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Spot {
    /// Counted from 1.
    pub(crate) place: usize,
    /// Whether it came after the order was written.
    pub(crate) new: bool,
}

/// What the page's rows ask of the orders, for all open tasks at once.
pub(crate) struct Lineup {
    pub(crate) orders: Orders,
    /// The rows of the open tasks.
    pub(crate) now: RowsNow,
    tasks: HashMap<TaskId, Spot>,
    rows: HashMap<Subtask, Spot>,
    global: Places,
}

impl Lineup {
    /// That of `tasks`, with their questions as `told` tells them and the settings of `build`.
    pub(crate) fn of(
        store: &ReadStore,
        orders: Orders,
        tasks: &[Arc<Task>],
        told: &TaskQuestions,
        build: &Build,
    ) -> Result<Lineup, Refusal> {
        let now = RowsNow::told(store, tasks, told, build)?;
        let open = || tasks.iter().filter(|task| task.open());
        let mut rows = HashMap::new();
        for task in open() {
            if let Ok(id) = task.id.parse() {
                rows.extend(Lineup::spots(orders.placed_rows(
                    task,
                    &id,
                    now.rows(&task.id).to_vec(),
                )));
            }
        }
        Ok(Lineup {
            tasks: Lineup::spots(orders.placed_tasks(open().map(|task| &**task)))
                .collect(),
            rows,
            global: orders
                .places(open().map(|task| (&**task, now.rows(&task.id).to_vec()))),
            now,
            orders,
        })
    }

    fn spots<K: Eq + Hash>(placed: Vec<Placed<K>>) -> impl Iterator<Item = (K, Spot)> {
        let placed = placed.into_iter().zip(1..);
        placed.map(|(Placed { key, new }, place)| (key, Spot { place, new }))
    }

    /// Where the open task `id` stands.
    pub(crate) fn task(&self, id: &TaskId) -> Option<Spot> {
        self.tasks.get(id).copied()
    }

    /// How many open rows all tasks have.
    pub(crate) fn open_rows(&self) -> usize {
        self.rows.len()
    }

    /// Where the open row `key` stands in its task.
    pub(crate) fn row(&self, key: &Subtask) -> Option<Spot> {
        self.rows.get(key).copied()
    }

    /// The place of the open row `key` among those of all tasks, counted from 1.
    pub(crate) fn global(&self, key: &Subtask) -> Option<usize> {
        self.global.place(key).map(|before| before + 1)
    }

    /// The base of the order of the rows of `task`.
    pub(crate) fn base(&self, task: &TaskId) -> Base {
        self.orders.of_task(task).base
    }
}
