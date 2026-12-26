//! Lines of the orders' log, as the program writes them.

use co_core::At;
use co_store::order::{Base, Change, SetRow, Stamp, Subtask};
use co_store::store::Store;

/// The orders by which work is offered, each written by the manager's session at the store's time.
pub trait Orders {
    /// The tasks among each other: `tasks`, the first one first.
    fn order_tasks(&self, tasks: &[&str]);

    /// The rows of `task`: `rows`, the first one first.
    fn order_rows(&self, task: &str, rows: &[&str]);

    /// `row` of `task` stands before every other row.
    fn put_first(&self, task: &str, row: &str);
}

impl Orders for Store {
    fn order_tasks(&self, tasks: &[&str]) {
        let keys = tasks.iter().map(|task| task.parse().expect("a task's id")).collect();
        write(self, |written| Change::Tasks { written, keys });
    }

    fn order_rows(&self, task: &str, rows: &[&str]) {
        let of = task.parse().expect("a task's id");
        let keys = rows.iter().map(|row| subtask(task, row)).collect();
        write(self, |written| Change::Subtasks { written, of, keys });
    }

    fn put_first(&self, task: &str, row: &str) {
        let first = SetRow {
            key: subtask(task, row),
            ahead: Vec::new(),
        };
        write(self, |written| Change::Set {
            written,
            keys: vec![first],
        });
    }
}

fn subtask(task: &str, row: &str) -> Subtask {
    Subtask {
        task: task.parse().expect("a task's id"),
        row: row.to_owned(),
    }
}

/// Appends the order that `order` makes of its stamp to the log of `store`.
fn write(store: &Store, order: impl FnOnce(Stamp) -> Change) {
    let written = store.write(|write| {
        let stamp = Stamp {
            at: At::from(write.now()),
            by: "local_manager".to_owned(),
            base: Base::default(),
            word: None,
        };
        write.add_rows(&[order(stamp)], "order")
    });
    written.expect("an order");
}
