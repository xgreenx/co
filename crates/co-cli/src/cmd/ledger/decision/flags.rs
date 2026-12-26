//! For whom a decision holds, what ends it and what it replaces, in the words the flags of `co decision` take.

use std::{
    fmt,
    str::FromStr,
};

use clap::Args;
use co_core::{
    DecisionId,
    Refusal,
    TaskId,
};
use co_ledger::decisions::{
    Ends,
    EndsError,
    Level,
    Reach,
    RowName,
};
use thiserror::Error;

/// For whom a decision holds, how long, and for which rows.
#[derive(Debug, Clone, Default, PartialEq, Eq, Args)]
pub struct ReachFlags {
    /// For whom it holds: task, T-0001, owner/repository, project:<name> or company. `task` is the one that records it.
    #[arg(long = "for", value_name = "WHOM")]
    pub whom: Option<Whom>,
    /// The rows it is for, only of a task: N1,N2, or all.
    #[arg(long)]
    pub rows: Option<ForRows>,
    /// What ends it: used (a go for one act), rows, task, a last day 2026-12-31, "when <what happens>", or replaced.
    #[arg(long)]
    pub ends: Option<Until>,
}

/// For whom a decision holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Whom {
    /// The task that records it.
    TheTask,
    /// Another task, named.
    Task(TaskId),
    /// A repository, a project or the company.
    Wider(Level),
}

/// The rows of a task a decision is for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ForRows {
    /// The whole task.
    All,
    /// These.
    Named(Vec<RowName>),
}

/// What ends a decision.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Until(pub Ends);

/// What a decision replaces.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Replaces {
    /// Nothing.
    Nothing,
    /// This one.
    Decision(DecisionId),
}

/// A word a flag does not take.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{0:?} is none of: {1}")]
pub struct FlagError(String, &'static str);

impl ReachFlags {
    /// Whether one of them is missing.
    pub fn lacks(&self) -> bool {
        let rows = matches!(self.whom, Some(Whom::Wider(_))) || self.rows.is_some();
        self.whom.is_none() || self.ends.is_none() || !rows
    }

    /// The reach the flags name; `task` is the task that records the decision. None while one is missing.
    pub fn reach(&self, task: Option<&TaskId>) -> Result<Option<Reach>, Refusal> {
        let Some(whom) = &self.whom else {
            return Ok(None);
        };
        let of_task = |task: TaskId| match &self.rows {
            None => None,
            Some(ForRows::All) => Some(Level::Task {
                task,
                rows: Vec::new(),
            }),
            Some(ForRows::Named(rows)) => Some(Level::Task {
                task,
                rows: rows.clone(),
            }),
        };
        let level = match whom {
            Whom::TheTask => of_task(task.cloned().ok_or_else(|| {
                Refusal::new("--for task needs the task: --task T-…, or --for T-…")
            })?),
            Whom::Task(task) => of_task(task.clone()),
            Whom::Wider(_) if self.rows.is_some() => {
                return Err(Refusal::new(format!(
                    "--rows is for a task alone; {whom} has none"
                )));
            }
            Whom::Wider(level) => Some(level.clone()),
        };
        match level.zip(self.ends.clone()) {
            Some((level, Until(ends))) => {
                Reach::of(level, ends).map(Some).map_err(Refusal::from)
            }
            None => Ok(None),
        }
    }
}

impl FromStr for Whom {
    type Err = FlagError;

    fn from_str(text: &str) -> Result<Whom, FlagError> {
        if text == "task" {
            return Ok(Whom::TheTask);
        }
        let task = text.parse().map(Whom::Task);
        task.or_else(|_| text.parse().map(Whom::Wider))
            .map_err(|_| {
                FlagError(
                    text.to_owned(),
                    "task, T-…, owner/repository, project:<name>, company",
                )
            })
    }
}

impl fmt::Display for Whom {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Whom::TheTask => f.write_str("task"),
            Whom::Task(task) => write!(f, "{task}"),
            Whom::Wider(Level::Project(name)) => write!(f, "project:{name}"),
            Whom::Wider(Level::Company) => f.write_str("company"),
            Whom::Wider(level) => write!(f, "{level}"),
        }
    }
}

impl FromStr for ForRows {
    type Err = FlagError;

    fn from_str(text: &str) -> Result<ForRows, FlagError> {
        if text == "all" {
            return Ok(ForRows::All);
        }
        text.split(',')
            .map(|name| name.trim().parse())
            .collect::<Result<Vec<RowName>, _>>()
            .map(ForRows::Named)
            .map_err(|_| {
                FlagError(
                    text.to_owned(),
                    "all, or the rows' names with commas: N1,N2",
                )
            })
    }
}

impl fmt::Display for ForRows {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ForRows::All => f.write_str("all"),
            ForRows::Named(rows) => {
                let names: Vec<String> = rows.iter().map(ToString::to_string).collect();
                f.write_str(&names.join(","))
            }
        }
    }
}

impl FromStr for Until {
    type Err = EndsError;

    fn from_str(text: &str) -> Result<Until, EndsError> {
        text.parse().map(Until)
    }
}

impl fmt::Display for Until {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.0 {
            Ends::Used => f.write_str("used"),
            Ends::Rows => f.write_str("rows"),
            Ends::Task => f.write_str("task"),
            Ends::On(day) => write!(f, "{day}"),
            Ends::When(event) => write!(f, "when {event}"),
            Ends::Replaced => f.write_str("replaced"),
        }
    }
}

impl Replaces {
    /// The decision, when it replaces one.
    pub fn decision(self) -> Option<DecisionId> {
        match self {
            Replaces::Nothing => None,
            Replaces::Decision(id) => Some(id),
        }
    }
}

impl FromStr for Replaces {
    type Err = FlagError;

    fn from_str(text: &str) -> Result<Replaces, FlagError> {
        match text {
            "none" => Ok(Replaces::Nothing),
            id => id
                .parse()
                .map(Replaces::Decision)
                .map_err(|_| FlagError(text.to_owned(), "P-…, none")),
        }
    }
}

impl fmt::Display for Replaces {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Replaces::Nothing => f.write_str("none"),
            Replaces::Decision(id) => write!(f, "{id}"),
        }
    }
}
