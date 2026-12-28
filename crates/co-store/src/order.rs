//! The orders by which work is offered: of the tasks among each other, of the rows inside each, and the rows that stand at
//! a place of their own among all. One log outside every task, `order/events.jsonl`: each line holds a whole list, and the
//! newest one of its kind and task stands.

use std::{
    cmp::Ordering,
    collections::{
        HashMap,
        HashSet,
    },
    fmt,
    hash::Hash,
    iter,
    num::ParseIntError,
    str::FromStr,
    sync::Arc,
};

use co_core::{
    At,
    Body,
    Orbit,
    Refuses,
    RowMoved,
    StoreJson,
    TaskId,
    WordId,
    json_lines,
};
use serde::{
    Deserialize,
    Serialize,
};
use thiserror::Error;

use crate::{
    log::LogRow,
    plan::Row,
    store::StoreError,
    task::{
        Place,
        Task,
        Tasks,
    },
};

mod put;

pub use put::{
    Put,
    PutError,
    Work,
};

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
    /// The rows that stand at a place of their own among all open rows, whatever the place of their task.
    Set {
        /// Who wrote it, when and from which one.
        #[serde(flatten)]
        written: Stamp,
        /// Each of them, the one set last at the end.
        keys: Vec<SetRow>,
    },
}

/// A row that stands at a place of its own among all open rows. The place is one more than those of `ahead` that are open,
/// so the row moves up as they end, and no other order moves it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetRow {
    /// The row.
    pub key: Subtask,
    /// The open rows before it when it was set.
    pub ahead: Vec<Subtask>,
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
    /// The word of the owner's that wrote it; none for one from a command.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub word: Option<WordId>,
}

#[derive(Serialize)]
struct Written<'c> {
    v: u32,
    #[serde(flatten)]
    change: &'c Change,
}

/// What a line says it is, before the rest of it is read.
#[derive(Deserialize)]
struct Head {
    v: u32,
    kind: Kind,
}

#[derive(PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Kind {
    Tasks,
    Subtasks,
    Set,
    /// A kind this version does not know.
    #[serde(other)]
    Other,
}

impl Change {
    /// Who wrote it, when and from which one.
    fn written(&self) -> &Stamp {
        match self {
            Change::Tasks { written, .. }
            | Change::Subtasks { written, .. }
            | Change::Set { written, .. } => written,
        }
    }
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

impl Base {
    /// Refuses a change made from this one once `stands` is the one that stands.
    fn still(self, stands: Base) -> Result<(), OrderError> {
        match self == stands {
            true => Ok(()),
            false => Err(OrderError::Moved { read: self, stands }),
        }
    }
}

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
#[derive(Clone, Debug)]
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
    /// The place at this end, counted from 0.
    pub fn place(self) -> usize {
        match self {
            End::First => 0,
            End::Last => usize::MAX,
        }
    }
}

impl<K: Clone + PartialEq> Placed<K> {
    /// The keys of an order that puts `key` behind the first `at` others of `placed`. What is new stays unnamed where it
    /// still stands last.
    fn put(key: &K, at: usize, placed: Vec<Placed<K>>) -> Vec<K> {
        let mut before: Vec<Placed<K>> =
            placed.into_iter().filter(|one| one.key != *key).collect();
        let behind = before.split_off(at.min(before.len()));
        let before = before.into_iter().map(|one| one.key);
        let behind = behind.into_iter().filter(|one| !one.new).map(|one| one.key);
        before
            .chain(iter::once(key.clone()))
            .chain(behind)
            .collect()
    }

    /// The keys of an order that puts `key` where a move to the orbit `to` wants it: first, behind the last other one that
    /// `now` says is wanted now, or last.
    fn on(
        to: Orbit,
        key: &K,
        placed: Vec<Placed<K>>,
        now: impl Fn(&K) -> bool,
    ) -> Vec<K> {
        let others = placed.iter().filter(|one| one.key != *key);
        let wanted = others.zip(1..).filter(|(one, _)| now(&one.key)).last();
        match to {
            Orbit::Now => Placed::put(key, End::First.place(), placed),
            Orbit::Next => Placed::put(key, wanted.map_or(0, |(_, at)| at), placed),
            Orbit::Later => Placed::put(key, End::Last.place(), placed),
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

    /// What `list`, a key a line, made from `base`, gives where `placed` holds now: what it names, then what it leaves out, in the
    /// places before. A new thing that it leaves out stays new. Refused whole for another base, for what is not open and
    /// for what is named twice.
    pub fn listed(
        &self,
        list: &str,
        base: Base,
        placed: &[Placed<K>],
    ) -> Result<Listed<K>, OrderError> {
        base.still(self.base)?;
        let open: HashMap<String, &K> = placed
            .iter()
            .map(|one| (one.key.to_string(), &one.key))
            .collect();
        let (mut keys, mut named, mut wrong) = (Vec::new(), HashSet::new(), Vec::new());
        for line in list.lines().map(str::trim).filter(|line| !line.is_empty()) {
            match open.get(line) {
                None => wrong.push(format!("{line} names nothing open here")),
                Some(key) if named.insert(*key) => keys.push((*key).clone()),
                Some(_) => wrong.push(format!("{line} is named twice")),
            }
        }
        if !wrong.is_empty() {
            return Err(OrderError::Wrong(wrong));
        }
        let left = placed
            .iter()
            .filter(|one| !named.contains(&one.key))
            .cloned();
        let (new, left_out): (Vec<Placed<K>>, Vec<Placed<K>>) =
            left.partition(|one| one.new);
        let [new, left_out] = [new, left_out]
            .map(|placed| placed.into_iter().map(|one| one.key).collect::<Vec<K>>());
        keys.extend(left_out.iter().cloned());
        Ok(Listed {
            keys,
            left_out,
            new,
        })
    }
}

/// The rows set to a place of their own.
#[derive(Clone, Debug, Default)]
pub struct SetRows {
    /// How many such lists were written.
    pub base: Base,
    /// The rows of the newest, ended ones too.
    rows: Vec<SetRow>,
}

impl SetRows {
    /// The list with `row` in it, of what is open in `all`; without `row` it is taken out.
    fn with(
        &self,
        key: &Subtask,
        row: Option<SetRow>,
        all: &[Placed<Subtask>],
    ) -> Vec<SetRow> {
        let open = |set: &&SetRow| all.iter().any(|one| one.key == set.key);
        let rest = self
            .rows
            .iter()
            .filter(open)
            .filter(|set| set.key != *key)
            .cloned();
        rest.chain(row).collect()
    }

    /// Whether `key` is set.
    pub fn holds(&self, key: &Subtask) -> bool {
        self.rows.iter().any(|set| set.key == *key)
    }

    /// The list that puts `key` at `place`, counted from 0, of the open rows `all`; past their end, it is the last.
    fn put(&self, key: &Subtask, place: usize, all: &[Placed<Subtask>]) -> Vec<SetRow> {
        let others = all.iter().filter(|one| one.key != *key);
        let row = SetRow {
            key: key.clone(),
            ahead: others.take(place).map(|one| one.key.clone()).collect(),
        };
        self.with(key, Some(row), all)
    }

    /// The list without `key`, of the open rows `all`.
    fn without(&self, key: &Subtask, all: &[Placed<Subtask>]) -> Vec<SetRow> {
        self.with(key, None, all)
    }

    /// `rows` with each open set one at its place, and the others round them in their order. Of those whose place has come,
    /// the one set last stands first.
    fn weave(&self, rows: Vec<Placed<Subtask>>) -> Vec<Placed<Subtask>> {
        let open: HashSet<&Subtask> = rows.iter().map(|one| &one.key).collect();
        let stands = self.rows.iter().filter(|set| open.contains(&set.key));
        let mut set: Vec<(usize, &Subtask)> = stands
            .map(|set| {
                (
                    set.ahead.iter().filter(|key| open.contains(key)).count(),
                    &set.key,
                )
            })
            .collect();
        let mut rest = rows.iter().filter(|one| !self.holds(&one.key));
        let mut woven = Vec::with_capacity(rows.len());
        while woven.len() < rows.len() {
            let due = set.iter().rposition(|(place, _)| *place <= woven.len());
            let next = due
                .map(|at| set.remove(at).1)
                .or_else(|| rest.next().map(|one| &one.key));
            let Some(key) = next else {
                // Only rows set behind this place are left. Of two set past the end, the later is the last.
                set.sort_by_key(|(place, _)| *place);
                woven.extend(set.drain(..).map(|(_, key)| key.clone()));
                break;
            };
            woven.push(key.clone());
        }
        let new: HashSet<Subtask> = rows
            .iter()
            .filter(|one| one.new)
            .map(|one| one.key.clone())
            .collect();
        let placed = woven.into_iter().map(|key| Placed {
            new: new.contains(&key),
            key,
        });
        placed.collect()
    }
}

/// The place of each open row among all of them.
#[derive(Clone, Debug, Default)]
pub struct Places(HashMap<String, usize>);

impl Places {
    /// The place of `row` of `task`; behind all others for one that has none.
    pub fn of(&self, task: &str, row: &Row) -> usize {
        let place = self.0.get(&format!("{task}/{}", row.id()));
        place.copied().unwrap_or(usize::MAX)
    }

    /// The place of `key`, counted from 0; none for what is no open row.
    pub fn place(&self, key: &Subtask) -> Option<usize> {
        self.0.get(&key.to_string()).copied()
    }
}

/// The orders by which work is offered: the tasks among each other, the rows of each, and the rows set to a place of their
/// own among all.
#[derive(Clone, Debug, Default)]
pub struct Orders {
    /// The tasks'.
    pub tasks: Order<TaskId>,
    /// The rows' of each task that has one.
    rows: HashMap<TaskId, Order<Subtask>>,
    /// The rows set to a place of their own.
    pub set: SetRows,
    /// The owner's words that wrote one of them.
    words: HashSet<WordId>,
}

impl FromStr for Orders {
    type Err = OrderError;

    fn from_str(log: &str) -> Result<Orders, OrderError> {
        let mut orders = Orders::default();
        for (at, line) in json_lines(log).into_iter().enumerate() {
            if line.trim().is_empty() {
                continue;
            }
            let unread = |source| OrderError::Line {
                line: at + 1,
                source,
            };
            let Head { v, kind } = serde_json::from_str(line).map_err(unread)?;
            // The orders before it still tell what comes first, and without any nobody is offered work.
            if v != VERSION || kind == Kind::Other {
                tracing::warn!(
                    line = at + 1,
                    "co_store::order: an order of a later version is passed over"
                );
                continue;
            }
            let change: Change = serde_json::from_str(line).map_err(unread)?;
            orders.words.extend(change.written().word);
            match change {
                Change::Tasks { keys, .. } => orders.tasks = orders.tasks.next(keys),
                Change::Subtasks { of, keys, .. } => {
                    let next = orders.of_task(&of).next(keys);
                    orders.rows.insert(of, next);
                }
                Change::Set { keys: rows, .. } => {
                    let base = Base(orders.set.base.0 + 1);
                    orders.set = SetRows { base, rows };
                }
            }
        }
        Ok(orders)
    }
}

impl Orders {
    /// The orders `tasks` records, a write included.
    pub fn of(tasks: &(impl Tasks + ?Sized)) -> Result<Orders, OrderError> {
        tasks.orders().map(Arc::unwrap_or_clone)
    }

    /// The same, read from their log.
    pub(crate) fn read(tasks: &(impl Tasks + ?Sized)) -> Result<Orders, OrderError> {
        Change::log_text(tasks)?.parse()
    }

    /// The open rows of `tasks`, each task with its plan's rows, in the one order they are offered in: the tasks in
    /// theirs, in each its rows in theirs, and each set row at its own place. Before all others stand those that a look
    /// found not to work.
    pub fn placed_all<'t>(
        &self,
        tasks: impl IntoIterator<Item = (&'t Task, Vec<Row>)>,
    ) -> Vec<Placed<Subtask>> {
        let mut open: Vec<(&Task, Vec<Row>)> =
            tasks.into_iter().filter(|(task, _)| task.open()).collect();
        open.sort_by(|(one, _), (other, _)| self.by_task(one, other));
        let mut failed = HashSet::new();
        let rows = open.into_iter().filter_map(|(task, rows)| {
            let id: TaskId = task.id.parse().ok()?;
            let broken = task.failed_rows().map(|row| Subtask {
                task: id.clone(),
                row: row.to_owned(),
            });
            failed.extend(broken);
            Some(self.placed_rows(task, &id, rows))
        });
        let rows = rows.flatten().collect();
        let mut placed = self.set.weave(rows);
        placed.sort_by_key(|one| !failed.contains(&one.key));
        placed
    }

    /// The place of each row of [`Orders::placed_all`].
    pub fn places<'t>(
        &self,
        tasks: impl IntoIterator<Item = (&'t Task, Vec<Row>)>,
    ) -> Places {
        let placed = self.placed_all(tasks).into_iter();
        Places(placed.map(|one| one.key.to_string()).zip(0..).collect())
    }

    /// Whether `word` wrote one of them.
    pub fn changed_by(&self, word: WordId) -> bool {
        self.words.contains(&word)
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
        let place = |task: &Task| {
            task.id
                .parse()
                .map_or(usize::MAX, |id| self.tasks.place(&id))
        };
        let key = |task: &Task| (!task.open(), place(task));
        key(one)
            .cmp(&key(other))
            .then_with(|| one.id.cmp(&other.id))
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

    /// The order that `body`, a move of `task` or of a row of it to an orbit, makes of the one that stands, written as
    /// `written` says but from its own base; none for any other line, and before the first order, which the orbits
    /// themselves give.
    pub fn moved(
        &self,
        tasks: &impl Tasks,
        task: &Task,
        body: &Body,
        written: Stamp,
    ) -> Result<Option<Change>, StoreError> {
        let Ok(id) = task.id.parse::<TaskId>() else {
            return Ok(None);
        };
        let wanted_now = |place: Place| place.orbit == Orbit::Now;
        Ok(match body {
            Body::Moved(moved) if self.tasks.stands() => {
                let listing = tasks.tasks()?;
                let placed = self.placed_tasks(listing.iter());
                let wanted = listing
                    .iter()
                    .filter(|task| task.place().is_some_and(wanted_now));
                let now: HashSet<TaskId> =
                    wanted.filter_map(|task| task.id.parse().ok()).collect();
                Some(Change::Tasks {
                    written: Stamp {
                        base: self.tasks.base,
                        ..written
                    },
                    keys: Placed::on(moved.to, &id, placed, |key| now.contains(key)),
                })
            }
            Body::RowMoved(moved) if self.of_task(&id).stands() => {
                let RowMoved {
                    row, to: Some(to), ..
                } = &**moved
                else {
                    return Ok(None);
                };
                let plan = tasks.plan(&task.id)?;
                let placed = self.placed_rows(task, &id, plan.rows());
                let subtask = Subtask {
                    task: id.clone(),
                    row: row.clone(),
                };
                Some(Change::Subtasks {
                    written: Stamp {
                        base: self.of_task(&id).base,
                        ..written
                    },
                    keys: Placed::on(*to, &subtask, placed, |key| {
                        task.row_places
                            .get(&key.row)
                            .copied()
                            .is_some_and(wanted_now)
                    }),
                    of: id,
                })
            }
            _ => None,
        })
    }

    /// The open ones of `tasks`, in their order.
    pub fn placed_tasks<'t>(
        &self,
        tasks: impl IntoIterator<Item = &'t Task>,
    ) -> Vec<Placed<TaskId>> {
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
    pub fn placed_rows(
        &self,
        task: &Task,
        id: &TaskId,
        rows: Vec<Row>,
    ) -> Vec<Placed<Subtask>> {
        let mut open: Vec<Row> = rows.into_iter().filter(Row::unfinished).collect();
        open.sort_by(|one, other| self.by_row(task, one, other));
        let order = self.of_task(id);
        let mut named = HashSet::new();
        // A label of marks alone names no row, and two rows can share a name.
        let names = open
            .iter()
            .map(Row::id)
            .filter(|name| !name.is_empty() && named.insert(*name));
        names
            .map(|name| Subtask {
                task: id.clone(),
                row: name.to_owned(),
            })
            .map(|key| Placed {
                new: order.is_new(&key),
                key,
            })
            .collect()
    }
}
