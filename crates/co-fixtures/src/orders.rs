//! Lines of the orders' log, as the program writes them.

use co_core::{
    At,
    TaskId,
};
use co_store::{
    order::{
        Base,
        Change,
        SetRow,
        Stamp,
        Subtask,
    },
    store::Store,
};

/// The orders by which work is offered, each written by the manager's session at the store's time.
pub trait Orders {
    /// Appends the order that `change` makes of its stamp.
    fn order(&self, change: impl Fn(Stamp) -> Change);

    /// The tasks among each other: `tasks`, the first one first.
    fn order_tasks(&self, tasks: &[&str]);

    /// The rows of `task`: `rows`, the first one first.
    fn order_rows(&self, task: &str, rows: &[&str]);

    /// `row` of `task` stands before every other row.
    fn put_first(&self, task: &str, row: &str);
}

impl Orders for Store {
    fn order(&self, change: impl Fn(Stamp) -> Change) {
        let written = self.write(|write| {
            let stamp = Stamp {
                at: At::from(write.now()),
                by: "local_manager".to_owned(),
                base: Base::default(),
                word: None,
            };
            write.add_rows(&[change(stamp)], "order")
        });
        written.expect("an order");
    }

    fn order_tasks(&self, tasks: &[&str]) {
        let keys: Vec<_> = tasks
            .iter()
            .map(|task| task.parse().expect("a task's id"))
            .collect();
        self.order(|written| Change::Tasks {
            written,
            keys: keys.clone(),
        });
    }

    fn order_rows(&self, task: &str, rows: &[&str]) {
        let of: TaskId = task.parse().expect("a task's id");
        let keys: Vec<_> = rows.iter().map(|row| subtask(task, row)).collect();
        self.order(|written| Change::Subtasks {
            written,
            of: of.clone(),
            keys: keys.clone(),
        });
    }

    fn put_first(&self, task: &str, row: &str) {
        let first = SetRow {
            key: subtask(task, row),
            ahead: Vec::new(),
        };
        self.order(|written| Change::Set {
            written,
            keys: vec![first.clone()],
        });
    }
}

fn subtask(task: &str, row: &str) -> Subtask {
    Subtask {
        task: task.parse().expect("a task's id"),
        row: row.to_owned(),
    }
}
