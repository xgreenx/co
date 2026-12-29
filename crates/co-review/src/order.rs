//! The orders by which work is offered, as members read them and the manager writes them: the tasks on the board among
//! each other, and the rows inside each.

use std::{
    collections::{
        HashMap,
        HashSet,
    },
    fmt,
    num::NonZeroUsize,
    sync::Arc,
};

use co_core::{
    MANAGER,
    Refusal,
    TaskId,
};
use co_store::{
    Label,
    OwnerCell,
    Plan,
    Row,
    called::called,
    order::{
        Base,
        Change,
        End,
        Listed,
        Orders,
        Placed,
        Put,
        Stamp,
        Subtask,
        Work,
    },
    roster::Directory,
    store::{
        ReadStore,
        Write,
    },
    task::{
        Task,
        Tasks,
    },
};

use crate::company::{
    Company,
    CompanyError,
};

/// One order as it stands: its base, then a line for each thing in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sequence {
    /// Which one it is.
    pub base: Base,
    /// Its lines: the key, how it came to its place, and what it is.
    pub lines: Vec<(String, By, String)>,
}

/// How a thing came to its place in an order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum By {
    /// The orders name it.
    Named,
    /// No order names it yet, so it stands last.
    New,
    /// It was set to this place among all rows.
    Set,
}

impl From<bool> for By {
    /// Whether it is new.
    fn from(new: bool) -> By {
        if new { By::New } else { By::Named }
    }
}

impl fmt::Display for By {
    /// The mark behind its key.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            By::Named => "",
            By::New => " new",
            By::Set => " set",
        })
    }
}

impl Sequence {
    /// What a row is: its points, its owner cell and its sentence.
    fn about(row: &Row) -> String {
        let points = match row.points {
            Some(points) => format!("{points} points"),
            None => "no points".to_owned(),
        };
        format!(
            "{points}, {}: {}",
            row.owner,
            Label::from(row.label.as_str()).name
        )
    }
}

impl fmt::Display for Sequence {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "base {}", self.base)?;
        for (key, by, about) in &self.lines {
            writeln!(f, "{key}{by}  {about}")?;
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

/// The open task `id` with its plan; refused for a closed one.
struct Epic {
    task: Task,
    plan: Arc<Plan>,
}

impl Epic {
    fn of(tasks: &impl Tasks, id: &TaskId) -> Result<Epic, CompanyError> {
        let task = tasks.load(id.as_str())?;
        if !task.open() {
            return Err(Refusal::new(format!(
                "{id} is closed; only an open task has an order"
            ))
            .into());
        }
        let plan = tasks.plan(id.as_str())?;
        Ok(Epic { task, plan })
    }

    fn placed(&self, orders: &Orders, id: &TaskId) -> Vec<Placed<Subtask>> {
        orders.placed_rows(&self.task, id, self.plan.rows())
    }
}

impl<S: AsRef<ReadStore>> Company<'_, S> {
    /// The board: every open task in its order, with its title.
    pub fn board_order(&self) -> Result<Sequence, CompanyError> {
        let store = self.store.as_ref();
        let (orders, listing) = (Orders::of(store)?, store.tasks()?);
        let placed = orders.placed_tasks(listing.iter());
        let lines = placed.into_iter().map(|Placed { key, new }| {
            let title = listing.iter().find(|task| task.id == key.as_str());
            let title = title.map(|task| task.title.clone()).unwrap_or_default();
            (key.to_string(), new.into(), title)
        });
        Ok(Sequence {
            base: orders.tasks.base,
            lines: lines.collect(),
        })
    }

    /// The open rows of `task` in their order, each with its points and its sentence.
    pub fn row_order(&self, task: &TaskId) -> Result<Sequence, CompanyError> {
        let store = self.store.as_ref();
        let (orders, epic) = (Orders::of(store)?, Epic::of(store, task)?);
        let rows = epic.plan.rows();
        let lines = epic
            .placed(&orders, task)
            .into_iter()
            .map(|Placed { key, new }| {
                let row = rows.iter().find(|row| row.open() && row.id() == key.row);
                (
                    key.to_string(),
                    new.into(),
                    row.map(Sequence::about).unwrap_or_default(),
                )
            });
        Ok(Sequence {
            base: orders.of_task(task).base,
            lines: lines.collect(),
        })
    }

    /// The open rows of all tasks in the one order they are offered in, each with its place, its points and its sentence.
    pub fn whole_order(&self) -> Result<Sequence, CompanyError> {
        let store = self.store.as_ref();
        let (orders, work) = (Orders::of(store)?, Work::of(store)?);
        let mut abouts: HashMap<String, String> = HashMap::new();
        for (task, rows) in &work.0 {
            for row in rows.iter().filter(|row| row.open()) {
                let key = format!("{}/{}", task.id, row.id());
                abouts.entry(key).or_insert_with(|| Sequence::about(row));
            }
        }
        let lines = work
            .placed(&orders)
            .into_iter()
            .zip(1..)
            .map(|(one, place)| {
                let by = match orders.set.holds(&one.key) {
                    true => By::Set,
                    false => one.new.into(),
                };
                let key = one.key.to_string();
                let about = abouts.remove(&key).unwrap_or_default();
                (key, by, format!("{place}. {about}"))
            });
        Ok(Sequence {
            base: orders.set.base,
            lines: lines.collect(),
        })
    }

    /// The keys of the open rows whose owner cell leaves them to more than the members it names: one that is free for a
    /// role, or that names a member who has not begun it.
    pub fn free_keys(&self) -> Result<HashSet<String>, CompanyError> {
        let work = Work::of(self.store.as_ref())?;
        let keys = work.0.iter().flat_map(|(task, rows)| {
            let open = rows.iter().filter(|row| row.open());
            let free = open.filter(|row| {
                matches!(row.cell(), Some(OwnerCell::Free(_) | OwnerCell::Wish(_)))
            });
            free.map(|row| format!("{}/{}", task.id, row.id()))
        });
        Ok(keys.collect())
    }
}

impl Company<'_> {
    /// Writes the whole order of the board, made from `base`; refused for a caller who is no manager.
    pub fn order_board(&mut self, list: &str, base: Base) -> Result<Set, CompanyError> {
        self.manages()?;
        let store = self.store;
        store.write(|write| {
            let (orders, listing) = (Orders::of(write)?, write.tasks()?);
            let listed =
                orders
                    .tasks
                    .listed(list, base, &orders.placed_tasks(listing.iter()))?;
            self.write_board(write, base, listed.keys.clone())?;
            Ok(Set::from((Orders::of(write)?.tasks.base, listed)))
        })
    }

    /// Writes the whole order of the rows of `task`, made from `base`; refused for a caller who is no manager.
    pub fn order_rows(
        &mut self,
        task: &TaskId,
        list: &str,
        base: Base,
    ) -> Result<Set, CompanyError> {
        self.manages()?;
        let store = self.store;
        store.write(|write| {
            let (orders, epic) = (Orders::of(write)?, Epic::of(write, task)?);
            let listed =
                orders
                    .of_task(task)
                    .listed(list, base, &epic.placed(&orders, task))?;
            self.write_rows(write, task, base, listed.keys.clone())?;
            Ok(Set::from((Orders::of(write)?.of_task(task).base, listed)))
        })
    }

    /// Puts an open task first or last on the board; refused for a caller who is no manager.
    pub fn place(&mut self, task: &TaskId, to: End) -> Result<(), CompanyError> {
        let (task, at) = (task.clone(), to.place());
        self.puts(Put::Task { task, at }, None).map(drop)
    }

    /// Puts an open row first or last in its task; refused for a caller who is no manager, and for a row that the plan has
    /// not open.
    pub fn place_row(&mut self, row: &Subtask, to: End) -> Result<(), CompanyError> {
        let (row, at) = (row.clone(), to.place());
        self.puts(Put::Row { row, at }, None).map(drop)
    }

    /// Sets an open row to `place` among all open rows, the first one being 1, whatever the place of its task, made from
    /// `base`; past their end, it is the last. The row set later to a place stands before one set there earlier. Refused for
    /// a caller who is no manager, for another base and for a row that is not open.
    pub fn set_place(
        &mut self,
        key: &Subtask,
        place: NonZeroUsize,
        base: Base,
    ) -> Result<Set, CompanyError> {
        let (row, at) = (key.clone(), place.get() - 1);
        self.puts(Put::Set { row, at }, Some(base))
    }

    /// Takes the place of its own back from an open row, which goes where the other orders put it; refused as
    /// [`Company::set_place`] is, and for a row that has none.
    pub fn unset_place(
        &mut self,
        key: &Subtask,
        base: Base,
    ) -> Result<Set, CompanyError> {
        self.puts(Put::Unset { row: key.clone() }, Some(base))
    }

    /// Writes the order that `put` makes of `base`; of the one that stands, without it. Refused for a caller who is no
    /// manager.
    fn puts(&mut self, put: Put, base: Option<Base>) -> Result<Set, CompanyError> {
        self.manages()?;
        let store = self.store;
        store.write(|write| self.put_within(write, &put, base))
    }

    /// The same as part of `write`, whoever calls.
    pub(crate) fn put_within(
        &self,
        write: &mut Write<'_>,
        put: &Put,
        base: Option<Base>,
    ) -> Result<Set, CompanyError> {
        let orders = Orders::of(write)?;
        let written = self.stamp(write, base.unwrap_or_else(|| put.stands(&orders)));
        let change = put.clone().change(write, &orders, written)?;
        write.add_rows(&[change], "order")?;
        Ok(Set {
            base: put.stands(&Orders::of(write)?),
            left_out: Vec::new(),
            new: Vec::new(),
        })
    }

    fn manages(&self) -> Result<(), CompanyError> {
        match Directory::managed_by(self.store.as_ref(), &self.session)? {
            true => Ok(()),
            false => Err(Refusal::new(format!(
                "the {} orders the work",
                called(MANAGER)
            ))
            .into()),
        }
    }

    fn stamp(&self, write: &Write<'_>, base: Base) -> Stamp {
        Stamp {
            at: write.now().into(),
            by: self.session.id.clone(),
            base,
            word: None,
        }
    }

    fn write_board(
        &self,
        write: &mut Write<'_>,
        base: Base,
        keys: Vec<TaskId>,
    ) -> Result<(), CompanyError> {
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
