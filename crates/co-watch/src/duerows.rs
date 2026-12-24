//! The plans' due rows: a row whose text says `due 2026-12-24` is told on that day to its owners and its task's lead,
//! and the rows a closed task's plan left open are told to that lead.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use co_core::{MANAGER, Refusal};
use co_messages::members::KeptStaff;
use co_messages::messages::record::Wake;
use co_store::roster::Roster;
use co_store::store::ReadStore;
use co_store::task::{Task, TaskFile, Tasks as _};
use co_store::{Plan, Row};
use co_usage::stamp::UtcDay as _;
use jiff::Timestamp;
use jiff::civil::Date;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::day::NextDay as _;
use crate::duty::{Duty, RETRY, Tell};
use crate::tried::Tried;

/// The due rows duty: one pass as each UTC day starts, over every task's plan, a closed one's too. A row written on the
/// day it is due, after that day's pass, is not told: `co plan` says so to its writer.
pub struct DueRows {
    /// The staff, whose tasks and roster the pass reads.
    pub staff: Arc<KeptStaff>,
    /// The store, whose plans it reads.
    pub store: Arc<ReadStore>,
    /// Each plan's read at the last pass.
    pub tried: Vec<Tried>,
}

/// What the due rows duty keeps between passes.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DueTold {
    /// When the last pass ran, which told every row due by its day and every close before it. The first pass, with
    /// none, tells the rows of its own day alone.
    #[serde(default)]
    pub at: Option<Timestamp>,
    /// The tasks whose plan did not read at that pass, each with the last pass that read it.
    #[serde(default)]
    pub unread: BTreeMap<String, Option<Timestamp>>,
}

/// Why a pass told nothing.
#[derive(Debug, Error)]
pub enum DueError {
    /// The tasks or the roster did not read.
    #[error(transparent)]
    Staff(#[from] Refusal),
}

/// A task as a pass reads it beside its plan.
struct Planned {
    id: String,
    /// Who hears of its rows: its lead still on the staff, else the managers.
    lead: String,
    /// When it closed; none while it is open.
    closed: Option<Timestamp>,
}

impl Planned {
    fn of(task: &Task, roster: &Roster) -> Planned {
        let gone: BTreeSet<String> = task
            .members
            .keys()
            .filter(|member| roster.by_session(member).is_none())
            .cloned()
            .collect();
        let closed = task.steps.last().filter(|_| !task.open());
        Planned {
            id: task.id.clone(),
            lead: task.lead(&gone).unwrap_or(MANAGER).to_owned(),
            closed: closed.map(|step| step.at.into()),
        }
    }
}

/// A row in a notice: the days it is due, whose it is, its state and the start of its label.
struct Listed<'r>(&'r Row);

impl fmt::Display for Listed<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Listed(row) = self;
        for day in row.due() {
            write!(f, "due {day}, ")?;
        }
        let state = row.state.as_deref().filter(|state| !state.is_empty());
        write!(
            f,
            "{}, {}: {}",
            row.own_part().trim(),
            state.unwrap_or("no state"),
            Row::cut(&row.label)
        )
    }
}

impl Duty for DueRows {
    const NAME: &'static str = "due-rows";
    type Told = DueTold;
    type Error = DueError;

    /// Until the next UTC day starts, or [`RETRY`] where a plan did not read.
    fn every(&self, now: Timestamp) -> Duration {
        let day = now.until_next_day();
        if self.tried.iter().any(|plan| plan.failed.is_some()) {
            day.min(RETRY)
        } else {
            day
        }
    }

    fn pass(&mut self, told: &mut DueTold, now: Timestamp) -> Result<Vec<Tell>, DueError> {
        let today = now.utc_day();
        let (roster, tasks) = self.staff.read(|index, roster| {
            let tasks: Vec<Planned> = index.tasks().map(|task| Planned::of(task, roster)).collect();
            (roster.clone(), tasks)
        })?;
        let mut due: BTreeMap<String, String> = BTreeMap::new();
        let mut left = Vec::new();
        let mut tried = Vec::with_capacity(tasks.len());
        let mut unread = BTreeMap::new();
        for task in tasks {
            let last = told.unread.get(&task.id).copied().unwrap_or(told.at);
            let falls = |day: &Date| *day <= today && last.map_or(*day == today, |last| *day > last.utc_day());
            let plan = self.store.text(&task.id, TaskFile::Plan);
            tried.push(Tried {
                what: format!("the read of {}'s {}, for its due rows", task.id, TaskFile::Plan),
                to: task.lead.clone(),
                failed: plan.as_ref().err().map(ToString::to_string),
            });
            let plan = match plan {
                Ok(text) => Plan::from(text.as_str()),
                Err(error) => {
                    tracing::warn!(task = %task.id, %error, "due rows: a plan did not read");
                    unread.insert(task.id, last);
                    continue;
                }
            };
            let mut open = String::new();
            for row in plan.rows() {
                if row.due().iter().any(falls) {
                    let owners = roster.members().iter().filter(|member| row.owned_by(&member.name));
                    let mut hear: BTreeSet<&str> = owners.map(|member| member.session.as_str()).collect();
                    hear.insert(&task.lead);
                    for member in hear {
                        *due.entry(member.to_owned()).or_default() += &format!("- {}, {}\n", task.id, Listed(&row));
                    }
                }
                if row.open() {
                    open += &format!("- {}\n", Listed(&row));
                }
            }
            let closed = last.is_some_and(|last| task.closed.is_some_and(|closed| closed > last));
            if closed && !open.is_empty() {
                let text = format!(
                    "{} closed with these rows of its {} open. Move each to an open task, or drop it:\n{open}",
                    task.id,
                    TaskFile::Plan
                );
                left.push(Tell::notice(task.lead, text, Wake::Now));
            }
        }
        told.at = Some(now);
        told.unread = unread;
        self.tried = tried;
        let due = due.into_iter().map(|(member, rows)| {
            let text = format!("Rows of each task's {} that fall due:\n{rows}", TaskFile::Plan);
            Tell::notice(member, text, Wake::Now)
        });
        Ok(due.chain(left).collect())
    }

    fn tried(&self) -> &[Tried] {
        &self.tried
    }
}
