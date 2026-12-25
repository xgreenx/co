//! Whether nobody can start a row now, worked out from what it names each time it is asked.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::{Arc, LazyLock};

use co_core::{Body, Finished, TaskId, pattern};
use regex::Regex;
use serde::{Deserialize, Serialize};

use super::{Plan, Row};
use crate::store::StoreError;
use crate::task::Task;

/// The state of a row that waits for what its plan names, and for nothing a person holds back.
const WAITING: &str = "waiting";
/// The cells of an `after` column that name nothing.
const NOTHING: [&str; 7] = ["", "-", "–", "—", "none", "any", "now"];
/// The words before the names in a cell: `after Mark`.
static OPENING: LazyLock<Regex> = pattern!(r"(?i)^(?:starts after|after|waits for|waits on)\s+");
/// What stands between two names.
static BETWEEN: LazyLock<Regex> = pattern!(r"\s*[,;]\s*(?:and\s+)?|\s+and\s+");

/// One thing a cell of names says a row waits for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Need {
    /// As written, without its marks.
    pub text: String,
    /// The task of another plan's row; none for a row of its own plan.
    pub task: Option<TaskId>,
    /// The row's id.
    pub row: String,
}

impl Need {
    /// Those `cell` lists: `Mark, T-0002 Runs`.
    pub(crate) fn listed(cell: &str) -> Vec<Need> {
        let bare = cell.trim();
        if NOTHING.contains(&bare.to_lowercase().as_str()) {
            return Vec::new();
        }
        let names = OPENING.replace(bare, "");
        let names = BETWEEN
            .split(&names)
            .map(|name| name.trim_matches([' ', '*', '_', '`']));
        names.filter(|name| !name.is_empty()).map(Need::of).collect()
    }

    /// The one that `name` says: `Mark`, or `T-0002 Runs` of another plan.
    pub fn of(name: &str) -> Need {
        let other = name
            .split_once(' ')
            .and_then(|(task, row)| Some((task.parse().ok()?, row.trim())));
        let (task, row) = match other {
            Some((task, row)) => (Some(task), row),
            None => (None, name),
        };
        Need {
            text: name.to_owned(),
            task,
            row: Row::id_of(row).to_owned(),
        }
    }
}

/// How what a row waits for stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Stands {
    /// It has work left.
    Open,
    /// It is done.
    Done,
    /// It was given up, so what the row waits for never came.
    Dropped,
    /// Its task closed while it had work left.
    Left,
    /// No plan read here has a row of this name, and no log its end.
    Unknown,
}

impl Stands {
    /// Whether it never comes as things stand.
    pub fn never(self) -> bool {
        matches!(self, Stands::Dropped | Stands::Left | Stands::Unknown)
    }
}

impl From<&Finished> for Stands {
    fn from(end: &Finished) -> Stands {
        match end.dropped {
            Some(_) => Stands::Dropped,
            None => Stands::Done,
        }
    }
}

impl Stands {
    /// How the rows named `id` among `rows` stand together: open while one of them is.
    fn of(id: &str, rows: &[Row]) -> Stands {
        let mut named = rows.iter().filter(|row| row.id() == id).peekable();
        if named.peek().is_none() {
            return Stands::Unknown;
        }
        let (mut stands, mut open) = (Stands::Dropped, false);
        for row in named {
            if row.done() || row.half_done() {
                stands = Stands::Done;
            }
            open |= !row.closed() && !row.half_closed();
        }
        if open { Stands::Open } else { stands }
    }
}

/// What a row waits for, or waited for, and how that stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Needed {
    /// What the row names.
    pub need: Need,
    /// How it stands.
    pub stands: Stands,
}

impl fmt::Display for Needed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "`{}`", self.need.text)?;
        match self.stands {
            Stands::Open | Stands::Done => Ok(()),
            Stands::Dropped => f.write_str(" (dropped)"),
            Stands::Left => f.write_str(" (open in a closed task)"),
            Stands::Unknown => f.write_str(" (no such row)"),
        }
    }
}

/// Why nobody can start a row now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Wait {
    /// Its state says so, as written.
    State(String),
    /// These have not come.
    For(Vec<Needed>),
}

impl fmt::Display for Wait {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Wait::State(state) => write!(f, "is {state}"),
            Wait::For(needed) => {
                let names: Vec<String> = needed.iter().map(ToString::to_string).collect();
                write!(f, "waits for {}", names.join(", "))
            }
        }
    }
}

impl Row {
    /// Whether its state is [`WAITING`] alone: it stands ready once what it names has come.
    pub(crate) fn is_waiting(&self) -> bool {
        self.standing() == WAITING
    }

    /// What it names to wait for, of its plan's rows `own` and of those `others` gives of another task's plan.
    pub fn needed<'p>(&self, own: &[Row], others: impl Fn(&TaskId) -> Option<&'p [Row]>) -> Vec<Needed> {
        let mut found: Vec<Needed> = Vec::new();
        let mut add = |need: Need, stands| {
            if found.iter().all(|one| one.need.text != need.text) {
                found.push(Needed { need, stands });
            }
        };
        for need in &self.needs {
            let stands = match &need.task {
                None => Stands::of(&need.row, own),
                Some(task) => others(task).map_or(Stands::Unknown, |rows| Stands::of(&need.row, rows)),
            };
            add(need.clone(), stands);
        }
        let rows = own.iter().filter(|other| other.open() || other.closed());
        for other in rows.filter(|other| self.waits_for(other)) {
            let stands = Stands::of(other.id(), own);
            // Two rows side by side name each other: the one left names a dropped one still, and waits for nothing.
            if stands != Stands::Dropped || self.comes_after(other) {
                add(Need::of(other.id()), stands);
            }
        }
        found
    }

    /// Why nobody can start it now, by the same rows as [`Row::needed`]; none for a row to start.
    pub fn wait<'p>(&self, own: &[Row], others: impl Fn(&TaskId) -> Option<&'p [Row]>) -> Option<Wait> {
        self.held(self.needed(own, others))
    }

    /// Why nobody can start it now, where what it names stands as `needed` says.
    fn held(&self, mut needed: Vec<Needed>) -> Option<Wait> {
        if let Some(state) = self.on_hold() {
            return Some(Wait::State(Row::cut(state)));
        }
        // Any other text may name more than the rows it starts with, so it ends no wait by itself.
        if self.is_waiting() && self.needs.is_empty() {
            return Some(Wait::State(WAITING.to_owned()));
        }
        needed.retain(|one| one.stands != Stands::Done);
        (!needed.is_empty()).then_some(Wait::For(needed))
    }
}

/// The rows of the open tasks' plans as one read has them, by which each row's wait is worked out.
#[derive(Clone, Debug, Default)]
pub struct Waits {
    open: BTreeMap<String, Vec<Row>>,
    /// The rows of each closed task that a row of an open one names.
    closed: BTreeMap<String, Vec<Row>>,
    /// How each row stood that a task's log has ended, by the task and the row's id: a plan may have dropped its line.
    ended: BTreeMap<String, BTreeMap<String, Stands>>,
}

impl Waits {
    /// Those of `tasks`, a store's, each with the plan that `text` reads for its id.
    pub fn of(tasks: &[Arc<Task>], text: impl Fn(&str) -> Result<String, StoreError>) -> Result<Waits, StoreError> {
        let read = |task: &Arc<Task>| Ok((task.id.clone(), Plan::from(text(&task.id)?.as_str()).rows()));
        let open = tasks.iter().filter(|task| task.open()).map(read);
        let open = open.collect::<Result<BTreeMap<_, _>, StoreError>>()?;
        let needs = open.values().flatten().flat_map(|row| &row.needs);
        let named: BTreeSet<&str> = needs
            .filter_map(|need| need.task.as_ref().map(TaskId::as_str))
            .collect();
        let over = tasks
            .iter()
            .filter(|task| !task.open() && named.contains(task.id.as_str()));
        let closed = over.map(read).collect::<Result<BTreeMap<_, _>, StoreError>>()?;
        let known = tasks.iter().filter(|task| task.open() || closed.contains_key(&task.id));
        let ended = known.map(|task| (task.id.clone(), Waits::ends(task))).collect();
        Ok(Waits { open, closed, ended })
    }

    /// How each row that `task`'s log has ended stood at its last end.
    fn ends(task: &Task) -> BTreeMap<String, Stands> {
        let ends = task.events.iter().filter_map(|event| match &event.body {
            Body::Finished(end) => Some((end.row.clone(), Stands::from(end))),
            _ => None,
        });
        ends.collect()
    }

    /// The rows of the open task `task`.
    pub fn rows(&self, task: &str) -> &[Row] {
        self.open.get(task).map(Vec::as_slice).unwrap_or_default()
    }

    /// The rows of each open task, by its id.
    pub fn tasks(&self) -> impl Iterator<Item = (&str, &[Row])> {
        self.open.iter().map(|(task, rows)| (task.as_str(), rows.as_slice()))
    }

    /// Why nobody can start `row` of the open task `task` now; none for a row to start.
    pub fn wait(&self, task: &str, row: &Row) -> Option<Wait> {
        row.held(self.needed(task, row))
    }

    /// What `row` of the open task `task` names to wait for, and how each stands.
    pub fn needed(&self, task: &str, row: &Row) -> Vec<Needed> {
        let mut needed = row.needed(self.rows(task), |other| self.named(other));
        for one in &mut needed {
            let of = one.need.task.as_ref().map_or(task, TaskId::as_str);
            match one.stands {
                Stands::Open if self.closed.contains_key(of) => one.stands = Stands::Left,
                Stands::Unknown => {
                    let ended = self.ended.get(of).and_then(|rows| rows.get(&one.need.row));
                    one.stands = ended.copied().unwrap_or(Stands::Unknown);
                }
                _ => {}
            }
        }
        needed
    }

    /// The rows of a task that a row names.
    fn named(&self, task: &TaskId) -> Option<&[Row]> {
        let rows = self.open.get(task.as_str());
        rows.or_else(|| self.closed.get(task.as_str())).map(Vec::as_slice)
    }
}
