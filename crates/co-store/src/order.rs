//! The orders by which work is offered: of the tasks among each other, and of the rows inside each. One log outside every
//! task, `order/events.jsonl`: each line holds a whole list, and the newest one of its kind and task stands.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::hash::Hash;
use std::iter;
use std::num::ParseIntError;
use std::str::FromStr;

use co_core::{At, Refuses, StoreJson, TaskId, json_lines};
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::log::LogRow;
use crate::plan::Row;
use crate::store::StoreError;
use crate::task::{Task, Tasks};

/// The version of the log's lines.
const VERSION: u32 = 1;

/// A row of a task's plan, named across all tasks: `T-0001/Menu`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Subtask {
    /// Its task.
    pub task: TaskId,
    /// Its row, as [`Row::id`] reads it.
    pub row: String,
}

/// A text that names no row of a task.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[error("{0:?} names no subtask, such as `T-0001/Menu`")]
pub struct SubtaskError(String);

impl Refuses for SubtaskError {}

impl FromStr for Subtask {
    type Err = SubtaskError;

    fn from_str(text: &str) -> Result<Subtask, SubtaskError> {
        let refused = || SubtaskError(text.to_owned());
        let (task, row) = text.split_once('/').ok_or_else(refused)?;
        if row.is_empty() || row.contains(char::is_whitespace) {
            return Err(refused());
        }
        Ok(Subtask {
            task: task.parse().map_err(|_| refused())?,
            row: row.to_owned(),
        })
    }
}

impl TryFrom<String> for Subtask {
    type Error = SubtaskError;

    fn try_from(text: String) -> Result<Subtask, SubtaskError> {
        text.parse()
    }
}

impl From<Subtask> for String {
    fn from(subtask: Subtask) -> String {
        subtask.to_string()
    }
}

impl fmt::Display for Subtask {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.task, self.row)
    }
}

/// A line of the log.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Change {
    /// The order of the tasks among each other.
    Tasks {
        /// Who wrote it, when and from which one.
        #[serde(flatten)]
        written: Stamp,
        /// Every task it places, the first one first.
        keys: Vec<TaskId>,
    },
    /// The order of one task's rows.
    Subtasks {
        /// Who wrote it, when and from which one.
        #[serde(flatten)]
        written: Stamp,
        /// The task.
        of: TaskId,
        /// Every row it places, the first one first.
        keys: Vec<Subtask>,
    },
}

/// Who wrote an order, when and from which one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stamp {
    /// When.
    pub at: At,
    /// The session that wrote it.
    pub by: String,
    /// The order it was made from: how many of its kind were written before it.
    pub base: Base,
}

#[derive(Serialize)]
struct Written<'c> {
    v: u32,
    #[serde(flatten)]
    change: &'c Change,
}

/// The version a line says it has.
#[derive(Deserialize)]
struct Versioned {
    v: u32,
}

impl LogRow for Change {
    const FOLDER: &'static str = "order";

    fn line(&self) -> Result<String, serde_json::Error> {
        StoreJson { ascii: false }.write(&Written {
            v: VERSION,
            change: self,
        })
    }
}

/// Why an order does not read, or is not written.
#[derive(Debug, Error)]
pub enum OrderError {
    /// The store could not be read or written.
    #[error(transparent)]
    Store(#[from] StoreError),
    /// A line that is no order.
    #[error("{folder} line {line}: {source}", folder = Change::FOLDER)]
    Line {
        /// The line's number, from 1.
        line: usize,
        /// Why.
        source: serde_json::Error,
    },
    /// A line another version of co wrote.
    #[error("{folder} line {line} is version {found}; this co reads {VERSION}", folder = Change::FOLDER)]
    Version {
        /// The line's number, from 1.
        line: usize,
        /// The version it has.
        found: u32,
    },
    /// The list was made from an order that another one replaced since.
    #[error(
        "the list was made from base {read}, and the order that stands is base {stands}: read `co order` again and make \
         it from there"
    )]
    Moved {
        /// The base it was made from.
        read: Base,
        /// The base that stands.
        stands: Base,
    },
    /// The list names what is not open, or one thing twice.
    #[error("the order stays as it was: {}", .0.join("; "))]
    Wrong(Vec<String>),
}

impl Refuses for OrderError {}

/// How many orders of one kind were written, as `co order` prints it: `none` before the first.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Base(u32);

impl fmt::Display for Base {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            0 => f.write_str("none"),
            written => written.fmt(f),
        }
    }
}

impl FromStr for Base {
    type Err = ParseIntError;

    fn from_str(text: &str) -> Result<Base, ParseIntError> {
        match text {
            "none" => Ok(Base::default()),
            number => number.parse().map(Base),
        }
    }
}

/// The newest order of one kind.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Order<K> {
    /// How many were written.
    pub base: Base,
    /// The place of each thing it names, closed ones too.
    places: HashMap<K, usize>,
}

impl<K> Default for Order<K> {
    fn default() -> Order<K> {
        Order {
            base: Base::default(),
            places: HashMap::new(),
        }
    }
}

/// A thing in an order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Placed<K> {
    /// Its key.
    pub key: K,
    /// Whether it came after the newest order was written.
    pub new: bool,
}

/// An end of an order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    /// Before all else.
    First,
    /// Behind all else, what is new included.
    Last,
}

impl End {
    /// The keys of an order that puts `key` at this end of `placed`. What is new stays unnamed where it still stands
    /// last.
    pub fn of<K: Clone + PartialEq>(self, key: &K, placed: Vec<Placed<K>>) -> Vec<K> {
        let rest = placed.into_iter().filter(|one| one.key != *key);
        match self {
            End::First => {
                let named = rest.filter(|one| !one.new).map(|one| one.key);
                iter::once(key.clone()).chain(named).collect()
            }
            End::Last => rest.map(|one| one.key).chain(iter::once(key.clone())).collect(),
        }
    }
}

/// A list checked against what is open.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listed<K> {
    /// All that the order places.
    pub keys: Vec<K>,
    /// Those of them that the list left out.
    pub left_out: Vec<K>,
    /// What is open and not placed: it came since the order before.
    pub new: Vec<K>,
}

impl<K: Clone + Eq + Hash + ToString> Order<K> {
    /// The order after one more that names `keys`.
    fn next(&self, keys: Vec<K>) -> Order<K> {
        Order {
            base: Base(self.base.0 + 1),
            places: keys.into_iter().zip(0..).collect(),
        }
    }

    /// Whether one was ever written.
    fn stands(&self) -> bool {
        self.base != Base::default()
    }

    /// The place of `key`; what it does not name stands behind all it names.
    fn place(&self, key: &K) -> usize {
        self.places.get(key).copied().unwrap_or(usize::MAX)
    }

    /// Whether `key` came after it was written.
    fn is_new(&self, key: &K) -> bool {
        self.stands() && !self.places.contains_key(key)
    }

    /// What `list`, made from `base`, gives where `placed` holds now: what it names, then what it leaves out, in the
    /// places before. A new thing that it leaves out stays new. Refused whole for another base, for what is not open and
    /// for what is named twice.
    pub fn listed(&self, list: Vec<K>, base: Base, placed: &[Placed<K>]) -> Result<Listed<K>, OrderError> {
        if base != self.base {
            return Err(OrderError::Moved {
                read: base,
                stands: self.base,
            });
        }
        let open: HashSet<&K> = placed.iter().map(|one| &one.key).collect();
        let mut named = HashSet::new();
        let mut wrong = Vec::new();
        for key in &list {
            if !open.contains(key) {
                wrong.push(format!("{} is not open", key.to_string()));
            } else if !named.insert(key) {
                wrong.push(format!("{} is named twice", key.to_string()));
            }
        }
        if !wrong.is_empty() {
            return Err(OrderError::Wrong(wrong));
        }
        let left = placed.iter().filter(|one| !named.contains(&one.key)).cloned();
        let (new, left_out): (Vec<Placed<K>>, Vec<Placed<K>>) = left.partition(|one| one.new);
        let [new, left_out] = [new, left_out].map(|placed| placed.into_iter().map(|one| one.key).collect::<Vec<K>>());
        let keys = list.into_iter().chain(left_out.iter().cloned()).collect();
        Ok(Listed { keys, left_out, new })
    }
}

/// The orders by which work is offered: the tasks among each other, and the rows of each.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Orders {
    /// The tasks'.
    pub tasks: Order<TaskId>,
    /// The rows' of each task that has one.
    rows: HashMap<TaskId, Order<Subtask>>,
}

impl FromStr for Orders {
    type Err = OrderError;

    fn from_str(log: &str) -> Result<Orders, OrderError> {
        let mut orders = Orders::default();
        for (at, line) in json_lines(log).into_iter().enumerate() {
            if line.trim().is_empty() {
                continue;
            }
            let unread = |source| OrderError::Line { line: at + 1, source };
            let Versioned { v } = serde_json::from_str(line).map_err(unread)?;
            if v != VERSION {
                return Err(OrderError::Version { line: at + 1, found: v });
            }
            match serde_json::from_str(line).map_err(unread)? {
                Change::Tasks { keys, .. } => orders.tasks = orders.tasks.next(keys),
                Change::Subtasks { of, keys, .. } => {
                    let next = orders.of_task(&of).next(keys);
                    orders.rows.insert(of, next);
                }
            }
        }
        Ok(orders)
    }
}

impl Orders {
    /// The orders `tasks` records, a write included.
    pub fn of(tasks: &(impl Tasks + ?Sized)) -> Result<Orders, OrderError> {
        Change::log_text(tasks)?.parse()
    }

    /// The order of the rows of `task`.
    pub fn of_task(&self, task: &TaskId) -> Order<Subtask> {
        self.rows.get(task).cloned().unwrap_or_default()
    }

    /// Which of two tasks comes first: the open ones in their order, new ones last by id, then the closed ones. Before
    /// the first order, [`Task::by_orbit`].
    pub fn by_task(&self, one: &Task, other: &Task) -> Ordering {
        if !self.tasks.stands() {
            return one.by_orbit(other);
        }
        let place = |task: &Task| task.id.parse().map_or(usize::MAX, |id| self.tasks.place(&id));
        let key = |task: &Task| (!task.open(), place(task));
        key(one).cmp(&key(other)).then_with(|| one.id.cmp(&other.id))
    }

    /// Which of two rows of `task` comes first, new ones last. Before the first order, [`Task::by_row_orbit`]. Rows that
    /// tie keep the plan's order in a stable sort.
    pub fn by_row(&self, task: &Task, one: &Row, other: &Row) -> Ordering {
        let order = task
            .id
            .parse::<TaskId>()
            .ok()
            .and_then(|id| Some((self.rows.get(&id)?, id)));
        let Some((order, id)) = order else {
            return task.by_row_orbit(one, other);
        };
        let place = |row: &Row| {
            order.place(&Subtask {
                task: id.clone(),
                row: row.id().to_owned(),
            })
        };
        place(one).cmp(&place(other))
    }

    /// The open ones of `tasks`, in their order.
    pub fn placed_tasks<'t>(&self, tasks: impl IntoIterator<Item = &'t Task>) -> Vec<Placed<TaskId>> {
        let mut open: Vec<&Task> = tasks.into_iter().filter(|task| task.open()).collect();
        open.sort_by(|one, other| self.by_task(one, other));
        let ids = open.into_iter().filter_map(|task| task.id.parse().ok());
        ids.map(|key| Placed {
            new: self.tasks.is_new(&key),
            key,
        })
        .collect()
    }

    /// The unfinished ones of `rows`, a plan's of `task`, in their order.
    pub fn placed_rows(&self, task: &Task, id: &TaskId, rows: Vec<Row>) -> Vec<Placed<Subtask>> {
        let mut open: Vec<Row> = rows.into_iter().filter(Row::unfinished).collect();
        open.sort_by(|one, other| self.by_row(task, one, other));
        let order = self.of_task(id);
        let subtasks = open.iter().map(|row| Subtask {
            task: id.clone(),
            row: row.id().to_owned(),
        });
        subtasks
            .map(|key| Placed {
                new: order.is_new(&key),
                key,
            })
            .collect()
    }
}
