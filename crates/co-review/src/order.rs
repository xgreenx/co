//! The orders by which work is offered, as members read them and the manager writes them: the tasks on the board among
//! each other, and the rows inside each.

use std::fmt;

use co_core::{MANAGER, Refusal, TaskId};
use co_store::called::called;
use co_store::order::{Base, Change, End, Listed, Orders, Placed, Stamp, Subtask};
use co_store::roster::Directory;
use co_store::store::{ReadStore, StoreError, Write};
use co_store::task::{Task, TaskFile, Tasks};
use co_store::{Label, Plan, Points, Row};

use crate::company::{Company, CompanyError};

/// One order as it stands: its base, then a line for each thing in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sequence {
    /// Which one it is.
    pub base: Base,
    /// Its lines: the key, whether no order names it yet, and what it is.
    pub lines: Vec<(String, bool, String)>,
}

impl fmt::Display for Sequence {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "base {}", self.base)?;
        for (key, new, about) in &self.lines {
            let new = if *new { " new" } else { "" };
            writeln!(f, "{key}{new}  {about}")?;
        }
        Ok(())
    }
}

/// An order written: which one stands now, and what the list did not name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Set {
    /// Which one it is.
    pub base: Base,
    /// What the list left out, which keeps its place behind the named.
    pub left_out: Vec<String>,
    /// What is new and stands last.
    pub new: Vec<String>,
}

impl fmt::Display for Set {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "base {}", self.base)?;
        for (what, keys) in [
            ("left out, behind the named ones", &self.left_out),
            ("new, at the end", &self.new),
        ] {
            if !keys.is_empty() {
                writeln!(f, "{what}: {}", keys.join(", "))?;
            }
        }
        Ok(())
    }
}

impl<K: ToString> From<(Base, Listed<K>)> for Set {
    fn from((base, listed): (Base, Listed<K>)) -> Set {
        let texts = |keys: Vec<K>| keys.iter().map(K::to_string).collect();
        Set {
            base,
            left_out: texts(listed.left_out),
            new: texts(listed.new),
        }
    }
}

/// How much work the rows of a plan are, open and done.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Sum {
    /// The points of the open rows.
    pub open: u32,
    /// The points of the done rows.
    pub done: u32,
    /// How many open rows have no points.
    pub without: usize,
}

impl From<&Plan> for Sum {
    fn from(plan: &Plan) -> Sum {
        let mut sum = Sum::default();
        let points = |row: &Row| row.points.map(|points: Points| u32::from(u8::from(points)));
        for row in plan.rows() {
            match (row.unfinished(), row.done(), points(&row)) {
                (true, _, Some(points)) => sum.open += points,
                (true, _, None) => sum.without += 1,
                (_, true, Some(points)) => sum.done += points,
                _ => {}
            }
        }
        sum
    }
}

impl fmt::Display for Sum {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} points open, {} done", self.open, self.done)?;
        match self.without {
            0 => Ok(()),
            1 => f.write_str(", 1 row without points"),
            rows => write!(f, ", {rows} rows without points"),
        }
    }
}

/// The open task `id` with its plan; refused for a closed one.
struct Epic {
    task: Task,
    plan: Plan,
}

impl Epic {
    fn of(tasks: &impl Tasks, id: &TaskId) -> Result<Epic, CompanyError> {
        let task = tasks.load(id.as_str())?;
        if !task.open() {
            return Err(Refusal::new(format!("{id} is closed; only an open task has an order")).into());
        }
        let plan = Plan::from(tasks.text(id.as_str(), TaskFile::Plan)?.as_str());
        Ok(Epic { task, plan })
    }

    fn placed(&self, orders: &Orders, id: &TaskId) -> Vec<Placed<Subtask>> {
        orders.placed_rows(&self.task, id, self.plan.rows())
    }
}

impl<S: AsRef<ReadStore>> Company<'_, S> {
    /// The board: every open task in its order, with its title and the points of its rows.
    pub fn board_order(&self) -> Result<Sequence, CompanyError> {
        let store = self.store.as_ref();
        let (orders, listing) = (Orders::of(store)?, store.tasks()?);
        let placed = orders.placed_tasks(listing.iter());
        let lines = placed.into_iter().map(|Placed { key, new }| {
            let title = listing.iter().find(|task| task.id == key.as_str());
            let title = title.map(|task| task.title.clone()).unwrap_or_default();
            let plan = Plan::from(store.text(key.as_str(), TaskFile::Plan)?.as_str());
            Ok((key.to_string(), new, format!("{title} ({})", Sum::from(&plan))))
        });
        Ok(Sequence {
            base: orders.tasks.base,
            lines: lines.collect::<Result<_, StoreError>>()?,
        })
    }

    /// The open rows of `task` in their order, each with its points and its sentence.
    pub fn row_order(&self, task: &TaskId) -> Result<Sequence, CompanyError> {
        let store = self.store.as_ref();
        let (orders, epic) = (Orders::of(store)?, Epic::of(store, task)?);
        let rows = epic.plan.rows();
        let lines = epic.placed(&orders, task).into_iter().map(|Placed { key, new }| {
            let row = rows.iter().find(|row| row.unfinished() && row.id() == key.row);
            let about = row.map(|row| {
                let points = match row.points {
                    Some(points) => format!("{points} points"),
                    None => "no points".to_owned(),
                };
                format!("{points}, {}: {}", row.owner, Label::from(row.label.as_str()).name)
            });
            (key.to_string(), new, about.unwrap_or_default())
        });
        Ok(Sequence {
            base: orders.of_task(task).base,
            lines: lines.collect(),
        })
    }
}

impl Company<'_> {
    /// Writes the whole order of the board, made from `base`; refused for a caller who is no manager.
    pub fn order_board(&mut self, list: Vec<TaskId>, base: Base) -> Result<Set, CompanyError> {
        self.manages()?;
        let store = self.store;
        store.write(|write| {
            let (orders, listing) = (Orders::of(write)?, write.tasks()?);
            let listed = orders.tasks.listed(list, base, &orders.placed_tasks(listing.iter()))?;
            self.write_board(write, base, listed.keys.clone())?;
            Ok(Set::from((Orders::of(write)?.tasks.base, listed)))
        })
    }

    /// Writes the whole order of the rows of `task`, made from `base`; refused for a caller who is no manager.
    pub fn order_rows(&mut self, task: &TaskId, list: Vec<Subtask>, base: Base) -> Result<Set, CompanyError> {
        self.manages()?;
        let store = self.store;
        store.write(|write| {
            let (orders, epic) = (Orders::of(write)?, Epic::of(write, task)?);
            let listed = orders.of_task(task).listed(list, base, &epic.placed(&orders, task))?;
            self.write_rows(write, task, base, listed.keys.clone())?;
            Ok(Set::from((Orders::of(write)?.of_task(task).base, listed)))
        })
    }

    /// Puts an open task first or last on the board; refused for a caller who is no manager.
    pub fn place(&mut self, task: &TaskId, to: End) -> Result<(), CompanyError> {
        self.manages()?;
        let store = self.store;
        store.write(|write| {
            let (orders, listing) = (Orders::of(write)?, write.tasks()?);
            Epic::of(write, task)?;
            let keys = to.of(task, orders.placed_tasks(listing.iter()));
            self.write_board(write, orders.tasks.base, keys)
        })
    }

    /// Puts an open row first or last in its task; refused for a caller who is no manager, and for a row that the plan has
    /// not open.
    pub fn place_row(&mut self, subtask: &Subtask, to: End) -> Result<(), CompanyError> {
        self.manages()?;
        let store = self.store;
        store.write(|write| {
            let task = &subtask.task;
            let (orders, epic) = (Orders::of(write)?, Epic::of(write, task)?);
            let placed = epic.placed(&orders, task);
            if !placed.iter().any(|one| one.key == *subtask) {
                return Err(Refusal::new(format!("{task} has no open row {}", subtask.row)).into());
            }
            self.write_rows(write, task, orders.of_task(task).base, to.of(subtask, placed))
        })
    }

    fn manages(&self) -> Result<(), CompanyError> {
        match Directory::load(self.store.as_ref())?.manages(&self.session) {
            true => Ok(()),
            false => Err(Refusal::new(format!("the {} orders the work", called(MANAGER))).into()),
        }
    }

    fn stamp(&self, write: &Write<'_>, base: Base) -> Stamp {
        Stamp {
            at: write.now().into(),
            by: self.session.id.clone(),
            base,
        }
    }

    fn write_board(&self, write: &mut Write<'_>, base: Base, keys: Vec<TaskId>) -> Result<(), CompanyError> {
        let written = self.stamp(write, base);
        Ok(write.add_rows(&[Change::Tasks { written, keys }], "order")?)
    }

    fn write_rows(
        &self,
        write: &mut Write<'_>,
        of: &TaskId,
        base: Base,
        keys: Vec<Subtask>,
    ) -> Result<(), CompanyError> {
        let written = self.stamp(write, base);
        let of = of.clone();
        Ok(write.add_rows(&[Change::Subtasks { written, of, keys }], "order")?)
    }
}
