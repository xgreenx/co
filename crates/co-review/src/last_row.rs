//! When a member has no row left to start: the line its leads hear once, before it stands idle.

use std::collections::BTreeSet;
use std::fmt;

use co_core::{Body, LastRows, Plan, Row};
use co_store::roster::{Member, Roster};
use co_store::store::Write;
use co_store::task::{Task, TaskFile, Tasks};

use crate::company::{Company, CompanyError};
use crate::plan::Freed;

/// A member whose open rows are all in open pull requests or wait for other rows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LastRow {
    /// The member's name.
    pub name: String,
    /// How many open rows it alone owns.
    pub rows: usize,
    /// How many pull requests it has open for them.
    pub prs: usize,
    /// Its rows that wait, each with the open rows it waits for.
    pub waiting: Vec<(String, Vec<String>)>,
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
            let waiting = self
                .waiting
                .iter()
                .map(|(row, first)| format!("`{row}` waits for `{}`", first.join("`, `")));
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
    /// A row counts when the member alone owns it and it waits for no open row; each open pull request it linked, on a
    /// task where it owns such a row, takes one off.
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
            for (task, rows) in &board.tasks {
                let mut owns = false;
                for row in rows.iter().filter(own) {
                    owns = true;
                    last.rows += 1;
                    held.insert(format!("{} {}", task.id, row.id()));
                    let first = row.first_of(rows);
                    if !first.is_empty() {
                        let first = first.into_iter().map(str::to_owned).collect();
                        last.waiting.push((row.id().to_owned(), first));
                    }
                }
                if owns {
                    let open = task
                        .prs
                        .iter()
                        .filter(|(url, by)| *by == session && !task.settled.contains_key(*url));
                    last.prs += open.count();
                }
                let free = rows.iter().filter(|row| {
                    row.free_for().is_some() && row.first_of(rows).is_empty() && Freed::to(member, row, task, &limits)
                });
                last.free.extend(free.map(|row| format!("{} {}", task.id, row.id())));
            }
            let to_start = last.rows - last.waiting.len();
            let had_one = ended.is_empty() || to_start + ended.len() > last.prs;
            if to_start > last.prs || !had_one || board.said(member, &held) {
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
