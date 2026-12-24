//! For whom a decision holds and what ends it, and whether it holds at a moment, which the plan, the task's state and
//! the calendar answer: closing a row needs no second step.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fmt;
use std::rc::Rc;
use std::str::FromStr;
use std::sync::Arc;

use co_core::{DecisionId, Plan, Refusal, Repo, Row, TaskId};
use co_store::task::{LoadError, Task, TaskFile, Tasks};
use jiff::civil::Date;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use super::CheckError;
use crate::day::Day;
use crate::projects::{ProjectName, Projects};
use crate::text::Words;

/// For whom a decision holds, and what ends it: only the pairs that fit each other.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "Pair", into = "Pair")]
pub struct Reach {
    level: Level,
    ends: Ends,
}

/// A reach as the log writes it, before its two halves are known to fit.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Pair {
    level: Level,
    ends: Ends,
}

/// For whom a decision holds.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    /// One task.
    Task {
        /// The task.
        task: TaskId,
        /// Its rows the decision is for; none for the whole task.
        rows: Vec<RowName>,
    },
    /// One repository, in every task.
    Repository(Repo),
    /// A project of `projects.toml`.
    Project(ProjectName),
    /// Everybody.
    Company,
}

/// What ends a decision. A task's is over with its task at the latest.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Ends {
    /// It was a go for one act, and never holds.
    Used,
    /// Each of its rows is done or dropped.
    Rows,
    /// Its task closes.
    Task,
    /// The day after this one, its last.
    On(Day),
    /// This happens, as `co decision end` then says.
    When(String),
    /// Another decision replaces it.
    Replaced,
}

/// A plan row's name, the first word of its label as [`Row::id`] reads it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct RowName(String);

/// A text that is no row's name.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[error("{0:?} is no row's name: the first word of its label")]
pub struct RowNameError(String);

/// A text that names no level wider than a task.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[error("{0:?} is no level: owner/repository, project:<name> or company")]
pub struct LevelError(String);

/// A text that is no end.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[error("{0:?} is no end: used, rows, task, a day such as 2026-12-31, \"when <words>\" or replaced")]
pub struct EndsError(String);

/// Why a level and an end make no reach.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
pub enum ReachError {
    /// A row or a task ends only what holds for a task.
    #[error("only a decision for a task ends with its rows or its task")]
    NoTask,
    /// Rows end only what names rows.
    #[error("a decision for the whole task names no rows to end with")]
    NoRows,
    /// A task's decision ends with its task at the latest.
    #[error("only a decision for a repository, a project or the company holds until another replaces it")]
    Endless,
    /// An event without words is found by nobody.
    #[error("the event that ends it needs words")]
    NoEvent,
}

impl From<ReachError> for Refusal {
    fn from(error: ReachError) -> Refusal {
        Refusal::new(error.to_string())
    }
}

/// Whether a decision holds at a moment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Hold {
    /// It holds.
    Holds,
    /// It is over.
    Over(Over),
    /// Nobody has said for whom it holds; it is not shown as holding.
    Unsorted,
}

/// Why a decision is over.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Over {
    /// This decision replaced it.
    Replaced(DecisionId),
    /// It was ended by hand, with this reason.
    Ended(String),
    /// Its one act needs it no more.
    Used,
    /// Its rows are done or dropped.
    Rows,
    /// Its task is closed.
    Task,
    /// Its last day is past.
    Past(Day),
}

/// The day and the tasks a decision is held against. Each task it is asked for is read once; one that cannot be read
/// ends nothing, so its decisions hold on.
pub struct Moment<'t, T: Tasks + ?Sized> {
    tasks: &'t T,
    today: Date,
    read: RefCell<BTreeMap<String, Option<Rc<State>>>>,
}

/// A task as an end asks for it.
struct State {
    open: bool,
    rows: Arc<[Row]>,
}

impl Reach {
    /// The reach of a decision for `level` until `ends`, an event's words on one line, when the two fit.
    pub fn of(level: Level, ends: Ends) -> Result<Reach, ReachError> {
        let ends = match ends {
            Ends::When(event) => Ends::When(event.one_line()),
            ends => ends,
        };
        match (&level, &ends) {
            (_, Ends::When(event)) if event.is_empty() => Err(ReachError::NoEvent),
            (Level::Task { rows, .. }, Ends::Rows) if rows.is_empty() => Err(ReachError::NoRows),
            (Level::Task { .. }, Ends::Replaced) => Err(ReachError::Endless),
            (Level::Repository(_) | Level::Project(_) | Level::Company, Ends::Rows | Ends::Task) => {
                Err(ReachError::NoTask)
            }
            _ => Ok(Reach { level, ends }),
        }
    }

    /// For whom.
    pub fn level(&self) -> &Level {
        &self.level
    }

    /// Until when.
    pub fn ends(&self) -> &Ends {
        &self.ends
    }

    /// Refused when its task, one of its rows or its project is none that `tasks` or `projects` hold.
    pub fn check(&self, tasks: &(impl Tasks + ?Sized), projects: &Projects) -> Result<(), CheckError> {
        match &self.level {
            Level::Task { task, rows } => {
                if !tasks.folders()?.contains(task.as_str()) {
                    return Err(Refusal::new(format!("{task} is no task")).into());
                }
                let plan = Plan::from(tasks.text(task.as_str(), TaskFile::Plan)?.as_str()).rows();
                match rows.iter().find(|name| !plan.iter().any(|row| name.names(row))) {
                    Some(name) => Err(Refusal::new(format!("the plan of {task} has no row {name}")).into()),
                    None => Ok(()),
                }
            }
            Level::Project(name) if !projects.has(name) => {
                let known: Vec<String> = projects.names().map(ToString::to_string).collect();
                Err(Refusal::new(format!("{name} is no project; there are: {}", known.join(", "))).into())
            }
            Level::Project(_) | Level::Repository(_) | Level::Company => Ok(()),
        }
    }
}

impl TryFrom<Pair> for Reach {
    type Error = ReachError;

    fn try_from(Pair { level, ends }: Pair) -> Result<Self, Self::Error> {
        Reach::of(level, ends)
    }
}

impl From<Reach> for Pair {
    fn from(Reach { level, ends }: Reach) -> Pair {
        Pair { level, ends }
    }
}

impl RowName {
    /// Whether `row` is the row it names.
    pub fn names(&self, row: &Row) -> bool {
        row.id() == self.0
    }
}

impl fmt::Display for RowName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl FromStr for RowName {
    type Err = RowNameError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        match Row::id_of(text) {
            name if name.is_empty() || name.contains(|c: char| c.is_whitespace() || c == '|' || c == ',') => {
                Err(RowNameError(text.to_owned()))
            }
            name => Ok(RowName(name.to_owned())),
        }
    }
}

impl TryFrom<String> for RowName {
    type Error = RowNameError;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        text.parse()
    }
}

impl From<RowName> for String {
    fn from(name: RowName) -> String {
        name.0
    }
}

impl FromStr for Level {
    type Err = LevelError;

    /// A level wider than a task: `owner/repository`, `project:<name>` or `company`.
    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let wrong = || LevelError(text.to_owned());
        match text.strip_prefix("project:") {
            Some(name) => name.parse().map(Level::Project).map_err(|_| wrong()),
            None if text == "company" => Ok(Level::Company),
            None => text.parse().map(Level::Repository).map_err(|_| wrong()),
        }
    }
}

impl FromStr for Ends {
    type Err = EndsError;

    /// `used`, `rows`, `task`, `replaced`, a day, or `when` and the event in words.
    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let wrong = || EndsError(text.to_owned());
        match text {
            "used" => Ok(Ends::Used),
            "rows" => Ok(Ends::Rows),
            "task" => Ok(Ends::Task),
            "replaced" => Ok(Ends::Replaced),
            text => match text.strip_prefix("when ").map(str::trim) {
                Some("") => Err(wrong()),
                Some(event) => Ok(Ends::When(event.to_owned())),
                None => text.parse().map(Ends::On).map_err(|_| wrong()),
            },
        }
    }
}

impl fmt::Display for Level {
    /// As a list names it beside a decision.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Level::Task { rows, .. } => match rows.as_slice() {
                [] => f.write_str("whole task"),
                rows => {
                    let names: Vec<String> = rows.iter().map(ToString::to_string).collect();
                    let word = if rows.len() == 1 { "row" } else { "rows" };
                    write!(f, "{word} {}", names.join(", "))
                }
            },
            Level::Repository(repo) => f.write_str(repo.as_str()),
            Level::Project(name) => write!(f, "project {name}"),
            Level::Company => f.write_str("the company"),
        }
    }
}

impl fmt::Display for Ends {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Ends::Used => f.write_str("for one act"),
            Ends::Rows => f.write_str("until its rows are done"),
            Ends::Task => f.write_str("until the task closes"),
            Ends::On(day) => write!(f, "through {day}"),
            Ends::When(event) => write!(f, "until {event}"),
            Ends::Replaced => f.write_str("until another replaces it"),
        }
    }
}

impl fmt::Display for Over {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Over::Replaced(new) => write!(f, "replaced by {new}"),
            Over::Ended(why) => write!(f, "ended: {why}"),
            Over::Used => f.write_str("used"),
            Over::Rows => f.write_str("its rows are done"),
            Over::Task => f.write_str("the task is closed"),
            Over::Past(day) => write!(f, "held through {day}"),
        }
    }
}

impl<'t, T: Tasks + ?Sized> Moment<'t, T> {
    /// `today`, with the tasks as `tasks` holds them.
    pub fn at(tasks: &'t T, today: Date) -> Moment<'t, T> {
        Moment {
            tasks,
            today,
            read: RefCell::default(),
        }
    }

    /// The moment with `task` and `plan` as a write under way leaves them, in place of what the tasks hold.
    pub fn with(self, task: &Task, plan: &Plan) -> Moment<'t, T> {
        let state = State {
            open: task.open(),
            rows: plan.rows().into(),
        };
        self.read.borrow_mut().insert(task.id.clone(), Some(Rc::new(state)));
        self
    }

    /// The moment with `task` open and its plan's `rows` as its caller keeps them, read from no file.
    pub fn open(self, task: &TaskId, rows: Arc<[Row]>) -> Moment<'t, T> {
        let state = State { open: true, rows };
        self.read
            .borrow_mut()
            .insert(task.as_str().to_owned(), Some(Rc::new(state)));
        self
    }

    /// Why a decision of this reach is over, or none while it holds. A row its plan no longer has ends nothing.
    pub(crate) fn over(&self, reach: &Reach) -> Option<Over> {
        let state = match &reach.level {
            Level::Task { task, .. } if reach.ends != Ends::Used => self.state(task),
            _ => None,
        };
        let ended = match (&reach.ends, &reach.level, &state) {
            (Ends::Used, ..) => Some(Over::Used),
            (Ends::On(last), ..) => (last.date() < self.today).then_some(Over::Past(*last)),
            (Ends::Rows, Level::Task { rows, .. }, Some(state)) => {
                rows.iter().all(|name| state.closed(name)).then_some(Over::Rows)
            }
            _ => None,
        };
        ended.or_else(|| state.is_some_and(|state| !state.open).then_some(Over::Task))
    }

    /// The task's state, read at the first ask; none for a task that cannot be read.
    fn state(&self, task: &TaskId) -> Option<Rc<State>> {
        if let Some(state) = self.read.borrow().get(task.as_str()) {
            return state.clone();
        }
        let state = match State::of(self.tasks, task) {
            Ok(state) => Some(Rc::new(state)),
            Err(error) => {
                tracing::warn!(%task, %error, "the task cannot be read: its decisions hold on");
                None
            }
        };
        self.read.borrow_mut().insert(task.to_string(), state.clone());
        state
    }
}

impl State {
    fn of(tasks: &(impl Tasks + ?Sized), task: &TaskId) -> Result<State, LoadError> {
        Ok(State {
            open: tasks.load(task.as_str())?.open(),
            rows: Plan::from(tasks.text(task.as_str(), TaskFile::Plan)?.as_str())
                .rows()
                .into(),
        })
    }

    /// Whether the plan has the row `name`, and it is closed.
    fn closed(&self, name: &RowName) -> bool {
        let mut named = self.rows.iter().filter(|row| name.names(row)).peekable();
        named.peek().is_some() && named.all(Row::closed)
    }
}
