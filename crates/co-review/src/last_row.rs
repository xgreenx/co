//! Which members have a row to work on now, and the line the leads of one with none left hear once, before it stands
//! idle.

use std::collections::BTreeSet;
use std::fmt;
use std::sync::Arc;

use co_core::{Body, LastRows, StaffLimits, TaskId};
use co_store::roster::{Member, Roster};
use co_store::store::{ReadStore, StoreError};
use co_store::task::{Listing, Task, TaskFile, Tasks};
use co_store::{Plan, Row};

use crate::company::{Company, CompanyError};
use crate::free::FreeRow;

/// Why nobody can start a row now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Wait {
    /// Its state says so, as written.
    State(String),
    /// It waits for these open rows of its plan.
    Rows(Vec<String>),
}

impl Wait {
    /// Why `row` waits among `rows`, the unfinished ones of its plan; none for a row to start.
    pub(crate) fn of(row: &Row, rows: &[Row]) -> Option<Wait> {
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
    pub free: Vec<FreeRow>,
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
            false => {
                let free = self.free.iter().map(|free| format!("{} {}", free.task, free.row.id()));
                free.collect::<Vec<_>>().join(", ")
            }
        };
        write!(f, " Free rows that fit: {free}.")
    }
}

/// An open task with its plan's unfinished rows.
struct OpenTask<'r> {
    task: Arc<Task>,
    rows: Vec<Row>,
    /// The member that alone owns each of `rows`.
    owners: Vec<Option<&'r Member>>,
}

impl OpenTask<'_> {
    /// What of it is `member`'s.
    fn share(&self, member: &Member) -> Share<'_> {
        let owned = self.rows.iter().zip(&self.owners);
        let mine = owned.filter(|(_, owner)| owner.is_some_and(|owner| owner.session == member.session));
        let rows: Vec<&Row> = mine.map(|(row, _)| row).collect();
        let linked = self.task.unsettled_links().filter(|(_, by)| *by == member.session);
        let linked: Vec<Option<&String>> = linked.map(|(pr, _)| self.task.pr_rows.get(pr)).collect();
        let waiting: Vec<(String, Wait)> = rows
            .iter()
            .filter_map(|row| Some((row.id().to_owned(), Wait::of(row, &self.rows)?)))
            .collect();
        let held = |row: &&&Row| {
            let requested = linked.iter().flatten().any(|named| *named == row.id());
            requested || waiting.iter().any(|(waits, _)| waits == row.id())
        };
        Share {
            ready: rows.iter().filter(|row| !held(row)).count(),
            rows,
            prs: linked.len(),
            rowless: linked.iter().filter(|named| named.is_none()).count(),
            waiting,
        }
    }
}

/// A member's part of one task.
struct Share<'p> {
    /// The unfinished rows it alone owns.
    rows: Vec<&'p Row>,
    /// Those that wait, each with why.
    waiting: Vec<(String, Wait)>,
    /// How many of its rows wait for nothing and have no open pull request that names them.
    ready: usize,
    /// How many of its pull requests are open.
    prs: usize,
    /// How many of those name no row.
    rowless: usize,
}

impl Share<'_> {
    /// How many rows it can work on now: each open pull request that names no row takes one off those that are ready.
    fn to_start(&self) -> usize {
        self.ready.saturating_sub(self.rowless)
    }
}

/// The open tasks as one read has them, in the order of the company's list.
pub(crate) struct Board<'r> {
    tasks: Vec<OpenTask<'r>>,
}

impl<'r> Board<'r> {
    /// The open ones of `listing`, each with the plan that `text` reads for its id and the owners among `members`.
    pub(crate) fn of(
        members: &'r [Member],
        mut listing: Listing,
        text: impl Fn(&str) -> Result<String, StoreError>,
    ) -> Result<Board<'r>, StoreError> {
        listing.tasks.sort_by(|one, other| one.by_orbit(other));
        let open = listing.tasks.into_iter().filter(|task| task.open());
        let sole = |row: &Row| {
            let mut owners = members.iter().filter(|one| row.owned_by(&one.name));
            owners.next().filter(|_| owners.next().is_none())
        };
        let read = |task: Arc<Task>| {
            let rows = Plan::from(text(&task.id)?.as_str()).unfinished();
            let owners = rows.iter().map(sole).collect();
            Ok(OpenTask { task, rows, owners })
        };
        Ok(Board {
            tasks: open.map(read).collect::<Result<_, StoreError>>()?,
        })
    }

    /// The free rows that `co take` gives `member` and that wait for nothing.
    pub(crate) fn free(&self, member: &Member, limits: &StaffLimits) -> Vec<FreeRow> {
        let of = |open: &OpenTask<'_>| {
            let rows = FreeRow::among(member, &open.rows, &open.task, limits);
            let free = rows.into_iter().map(|row| FreeRow {
                task: open.task.id.clone(),
                row: row.clone(),
            });
            free.collect::<Vec<_>>()
        };
        self.tasks.iter().flat_map(of).collect()
    }

    /// Whether the leads heard already that `member` has no row after `rows`.
    fn said(&self, member: &Member, rows: &BTreeSet<String>) -> bool {
        let events = self.tasks.iter().flat_map(|planned| &planned.task.events);
        events
            .filter_map(|event| match &event.body {
                Body::LastRows(last) if last.member == member.session => Some(&last.rows),
                _ => None,
            })
            .any(|said| rows.is_subset(said))
    }
}

impl<S: AsRef<ReadStore>> Company<'_, S> {
    /// The sessions of `roster` that a freed row is not offered to: each with a row to work on now, counted as
    /// [`Company::last_row`] counts them.
    pub fn busy(&self, roster: &Roster) -> Result<BTreeSet<String>, CompanyError> {
        let snapshot = self.store.as_ref().snapshot()?;
        let board = Board::of(roster.members(), snapshot.tasks()?, |id| snapshot.planned(id))?;
        let at_work = |member: &&Member| board.tasks.iter().any(|planned| planned.share(member).to_start() > 0);
        let busy = roster.members().iter().filter(at_work);
        Ok(busy.map(|member| member.session.clone()).collect())
    }
}

impl Company<'_> {
    /// What the leads of `task_id` hear of the staff member `session` after its pull request was linked there, or after
    /// a write closed its rows `ended` there: that it has no row left to start. None while it has one, when it owns no
    /// open row there and `ended` none, and when they heard it for these rows before; the task records that they did.
    ///
    /// A row counts when it is unfinished, the member alone owns it and nothing holds it ([`Wait`]); an open pull
    /// request it linked takes off the row it names, or one among the rows of its own task where it names none.
    pub fn last_row(
        &mut self,
        task_id: &TaskId,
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
            let board = Board::of(roster.members(), write.tasks()?, |id| write.text(id, TaskFile::Plan))?;
            let here = |planned: &&OpenTask<'_>| planned.task.id == task_id.as_str();
            let owns_here = board.tasks.iter().find(here);
            if ended.is_empty() && owns_here.is_none_or(|planned| planned.share(member).rows.is_empty()) {
                return Ok(None);
            }
            let mut held: BTreeSet<String> = ended.iter().map(|row| format!("{task_id} {row}")).collect();
            let mut last = LastRow {
                name: member.name.clone(),
                rows: 0,
                prs: 0,
                waiting: Vec::new(),
                free: board.free(member, &limits),
            };
            let (mut to_start, mut had_one) = (0, ended.is_empty());
            for planned in &board.tasks {
                let (task, share) = (&planned.task, planned.share(member));
                to_start += share.to_start();
                had_one |= here(&planned) && share.ready + ended.len() > share.rowless;
                held.extend(share.rows.iter().map(|row| format!("{} {}", task.id, row.id())));
                last.rows += share.rows.len();
                last.prs += if share.rows.is_empty() { 0 } else { share.prs };
                last.waiting.extend(share.waiting);
            }
            if to_start > 0 || !had_one || board.said(member, &held) {
                return Ok(None);
            }
            let heard = LastRows {
                member: member.session.clone(),
                rows: held,
            };
            self.append(write, task_id.as_str(), heard.into(), None)?;
            Ok(Some(last))
        })
    }
}
