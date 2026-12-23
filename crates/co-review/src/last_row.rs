//! When a member has no row left to start: the line its leads hear once, before it stands idle.

use std::collections::BTreeSet;
use std::fmt;

use co_core::{Body, LastRows, Plan, Row};
use co_store::roster::Member;
use co_store::store::Write;
use co_store::task::{Task, TaskFile, Tasks};

use crate::company::{Company, CompanyError};
use crate::plan::Freed;

/// Why nobody can start a row now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Wait {
    /// Its state says so, as written.
    State(String),
    /// It waits for these open rows of its plan.
    Rows(Vec<String>),
}

impl Wait {
    /// Why `row` waits among `rows`, the open ones of its plan; none for a row to start.
    fn of(row: &Row, rows: &[Row]) -> Option<Wait> {
        if let Some(state) = row.on_hold() {
            return Some(Wait::State(Row::cut(state)));
        }
        let first = row.first_of(rows);
        (!first.is_empty()).then(|| Wait::Rows(first.into_iter().map(str::to_owned).collect()))
    }
}

impl fmt::Display for Wait {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Wait::State(state) => write!(f, "is {state}"),
            Wait::Rows(first) => write!(f, "waits for `{}`", first.join("`, `")),
        }
    }
}

/// A member whose open rows are all in open pull requests or wait for other rows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LastRow {
    /// The member's name.
    pub name: String,
    /// How many open rows it alone owns.
    pub rows: usize,
    /// How many pull requests it has open for them.
    pub prs: usize,
    /// Its rows that wait, each with why.
    pub waiting: Vec<(String, Wait)>,
    /// The free rows it can take now.
    pub free: Vec<String>,
}

/// How many of `what` there are, `no` for none.
fn count(many: usize, what: &str) -> String {
    match many {
        0 => format!("no {what}"),
        1 => format!("1 {what}"),
        many => format!("{many} {what}s"),
    }
}

impl fmt::Display for LastRow {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} owns {}", self.name, count(self.rows, "open row"))?;
        if self.rows > 0 {
            write!(f, " and has {}; ", count(self.prs, "open pull request"))?;
        }
        if self.rows == 0 {
            f.write_str(".")?;
        } else if self.waiting.is_empty() {
            f.write_str("no other row waits for them.")?;
        } else {
            let waiting = self.waiting.iter().map(|(row, wait)| format!("`{row}` {wait}"));
            write!(f, "{}.", waiting.collect::<Vec<_>>().join("; "))?;
        }
        let free = match self.free.is_empty() {
            true => "none".to_owned(),
            false => self.free.join(", "),
        };
        write!(f, " Free rows that fit: {free}.")
    }
}

/// The open tasks as one write reads them.
struct Board {
    /// Each with its plan's open rows.
    tasks: Vec<(Task, Vec<Row>)>,
}

impl Board {
    fn of(write: &Write<'_>) -> Result<Board, CompanyError> {
        let listing = write.tasks()?;
        let open = listing.tasks.into_iter().filter(Task::open);
        let read = |task: Task| {
            let plan = write.text(&task.id, TaskFile::Plan)?;
            Ok((task, Plan::from(plan.as_str()).open_rows()))
        };
        Ok(Board {
            tasks: open.map(read).collect::<Result<_, CompanyError>>()?,
        })
    }

    /// The task and rows of `task_id`.
    fn rows_of(&self, task_id: &str) -> &[Row] {
        self.tasks
            .iter()
            .find(|(task, _)| task.id == task_id)
            .map_or(&[], |(_, rows)| rows)
    }

    /// Whether the leads heard already that `member` has no row after `rows`.
    fn said(&self, member: &Member, rows: &BTreeSet<String>) -> bool {
        let events = self.tasks.iter().flat_map(|(task, _)| &task.events);
        events
            .filter_map(|event| match &event.body {
                Body::LastRows(last) if last.member == member.session => Some(&last.rows),
                _ => None,
            })
            .any(|said| rows.is_subset(said))
    }
}

impl Company<'_> {
    /// What the leads of `task_id` hear of the staff member `session` after its pull request was linked there, or after
    /// a write closed its rows `ended` there: that it has no row left to start. None while it has one, when it owns no
    /// open row there and `ended` none, and when they heard it for these rows before; the task records that they did.
    ///
    /// A row counts when the member alone owns it and nothing holds it ([`Wait`]); each open pull request it linked takes
    /// one off among the rows of its own task.
    pub fn last_row(
        &mut self,
        task_id: &str,
        session: &str,
        ended: &[String],
    ) -> Result<Option<LastRow>, CompanyError> {
        let roster = self.staff()?;
        let Some(member) = roster.by_session(session) else {
            return Ok(None);
        };
        let limits = self.build.limits()?;
        let store = self.store;
        store.write(|write| {
            let board = Board::of(write)?;
            let own = |row: &&Row| {
                let owners = roster.members().iter().filter(|one| row.owned_by(&one.name));
                owners.map(|one| &one.session).eq([&member.session])
            };
            if ended.is_empty() && !board.rows_of(task_id).iter().any(|row| own(&row)) {
                return Ok(None);
            }
            let mut held: BTreeSet<String> = ended.iter().map(|row| format!("{task_id} {row}")).collect();
            let mut last = LastRow {
                name: member.name.clone(),
                rows: 0,
                prs: 0,
                waiting: Vec::new(),
                free: Vec::new(),
            };
            let (mut to_start, mut had_one) = (0, ended.is_empty());
            for (task, rows) in &board.tasks {
                let mine: Vec<&Row> = rows.iter().filter(own).collect();
                let waits: Vec<(String, Wait)> = mine
                    .iter()
                    .filter_map(|row| Some((row.id().to_owned(), Wait::of(row, rows)?)))
                    .collect();
                let linked = task
                    .prs
                    .iter()
                    .filter(|(url, by)| *by == session && !task.settled.contains_key(*url));
                let (free_to_start, prs) = (mine.len() - waits.len(), linked.count());
                to_start += free_to_start.saturating_sub(prs);
                had_one |= task.id == task_id && free_to_start + ended.len() > prs;
                held.extend(mine.iter().map(|row| format!("{} {}", task.id, row.id())));
                last.rows += mine.len();
                last.prs += if mine.is_empty() { 0 } else { prs };
                last.waiting.extend(waits);
                let free = rows.iter().filter(|row| {
                    row.free_for().is_some() && Wait::of(row, rows).is_none() && Freed::to(member, row, task, &limits)
                });
                last.free.extend(free.map(|row| format!("{} {}", task.id, row.id())));
            }
            if to_start > 0 || !had_one || board.said(member, &held) {
                return Ok(None);
            }
            let heard = LastRows {
                member: member.session.clone(),
                rows: held,
            };
            self.append(write, task_id, heard.into(), None)?;
            Ok(Some(last))
        })
    }
}
