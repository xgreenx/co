//! Which plan row a linked pull request is for: what tells the row that waits for a review from those left to start.

use std::fmt;

use co_core::{PrRow, PullRequestRef, Refusal, TaskId};
use co_store::task::{Task, TaskFile, Tasks as _};
use co_store::{OwnerCell, Plan, Row};

use crate::company::{Company, CompanyError};
use crate::take::Taking;

/// The row a pull request is for, as far as the plan tells it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RowOfPr {
    /// This row, which the task's log holds.
    Named(String),
    /// This row, which the link took for the member who linked it, and the task after it.
    Taken(Box<(Task, Row)>),
    /// This row, which the log holds and the link could not take for the member, and why.
    Untaken(String, Refusal),
    /// One of these, the open rows of the member who linked it.
    OneOf(Vec<String>),
    /// None: that member has no open row in the task.
    NoRow,
}

/// An open row of a task's plan, which [`Company::open_row`] found there.
#[derive(Clone, Debug)]
pub struct OpenRow {
    id: String,
    begun: Begun,
}

/// Who began a row that a link names.
#[derive(Clone, Debug)]
enum Begun {
    /// Its owners, before the link.
    Before,
    /// The link, for its member, and the task after it.
    Now(Box<(Task, Row)>),
    /// Nobody: the take was refused, which stops no link.
    Refused(Refusal),
}

impl Begun {
    fn of(take: Result<(Task, Row), CompanyError>) -> Result<Begun, CompanyError> {
        match take {
            Ok(taken) => Ok(Begun::Now(Box::new(taken))),
            // Its first line says why; the others list the rows to take in its place.
            Err(CompanyError::Refused(why)) => {
                let first = why.reason().lines().next().unwrap_or_default();
                Ok(Begun::Refused(Refusal::new(first.to_owned())))
            }
            Err(error) => Err(error),
        }
    }

    /// What the link says of the row `id`.
    fn row(self, id: String) -> RowOfPr {
        match self {
            Begun::Before => RowOfPr::Named(id),
            Begun::Now(taken) => RowOfPr::Taken(taken),
            Begun::Refused(why) => RowOfPr::Untaken(id, why),
        }
    }
}

/// What the member reads after the link.
#[derive(Clone, Debug)]
pub struct RowLine<'l> {
    /// The task.
    pub task: &'l TaskId,
    /// The pull request.
    pub pr: &'l PullRequestRef,
    /// Its row.
    pub row: &'l RowOfPr,
}

impl fmt::Display for RowLine<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let RowLine { task, pr, row } = self;
        match row {
            RowOfPr::Named(row) => writeln!(f, "{pr} is for row {row}."),
            RowOfPr::Taken(taken) => writeln!(f, "{pr} is for row {}, which is yours now.", taken.1.id()),
            RowOfPr::Untaken(row, why) => writeln!(f, "{pr} is for row {row}, which you have not taken: {why}"),
            RowOfPr::OneOf(rows) => writeln!(
                f,
                "You have several open rows in {task}: {}. Name the one it is for: `co pr link {task} {pr} --row <row>`.",
                rows.join(", ")
            ),
            RowOfPr::NoRow => Ok(()),
        }
    }
}

impl Company<'_> {
    /// The open row `named` of `task_id`'s plan for a request this session links, and the task as the take left it, where
    /// nobody had begun the row: a standing member takes it, where a take gives it. Refused where the plan has no such
    /// row or another member took it, before anything of the link is written.
    pub fn open_row(&mut self, task_id: &TaskId, named: &str) -> Result<OpenRow, CompanyError> {
        let rows = Plan::from(self.store.text(task_id.as_str(), TaskFile::Plan)?.as_str()).unfinished();
        let Some(row) = rows.iter().find(|row| row.id() == named) else {
            let ids: Vec<&str> = rows.iter().map(|row| row.id()).collect();
            let ids = ids.join(", ");
            return Err(Refusal::new(format!("{task_id} has no open row {named}; its open rows: {ids}.")).into());
        };
        let task = self.store.load(task_id.as_str())?;
        let roster = self.staff()?;
        let mine = |by: &str| {
            let known = self.member_of(&task, &roster).and_then(|member| task.names.get(member));
            known.is_some_and(|name| name == by)
        };
        let begun = match (row.cell(), roster.by_session(&self.session.id)) {
            (Some(OwnerCell::Took { by, .. }), _) if !mine(by) => {
                return Err(Refusal::new(format!("row {named} of {task_id} is {by}'s, who took it.")).into());
            }
            (Some(OwnerCell::Free(_) | OwnerCell::Wish(_)), Some(_)) => Begun::of(self.take_begun(task_id, named))?,
            (Some(OwnerCell::Only(names)), Some(_)) if names.len() == 1 => Begun::of(self.take_begun(task_id, named))?,
            _ => Begun::Before,
        };
        Ok(OpenRow {
            id: named.to_owned(),
            begun,
        })
    }

    /// Records which row of `task_id`'s plan `pr`, linked by this session's member, is for: `named`, or else the one
    /// recorded before, or the member's only open row there, which a standing member takes with it where nobody has begun
    /// it. A row recorded already is written no second time. Refused where the member's link does not stand.
    pub fn row_of(
        &mut self,
        task_id: &TaskId,
        pr: &PullRequestRef,
        named: Option<OpenRow>,
    ) -> Result<RowOfPr, CompanyError> {
        let store = self.store;
        let (roster, limits) = (self.staff()?, self.build.limits()?);
        store.write(|write| {
            let task = write.load(task_id.as_str())?;
            let member = task.member_id(&self.session.id);
            if task.prs.get(pr).is_none_or(|by| by != member) {
                return Err(Refusal::new(format!("{task_id} links no {pr} of yours.")).into());
            }
            let held = task.pr_rows.get(pr);
            let mut begun = Begun::Before;
            let row = match named {
                Some(open) => {
                    begun = open.begun;
                    open.id
                }
                None => {
                    if let Some(held) = held {
                        return Ok(RowOfPr::Named(held.clone()));
                    }
                    let name = task.names.get(member).map_or("", String::as_str);
                    let plan = write.text(task_id.as_str(), TaskFile::Plan)?;
                    let mut own = Plan::from(plan.as_str()).unfinished();
                    own.retain(|row| row.owned_by(name));
                    let row = match own.as_slice() {
                        [row] => row,
                        [] => return Ok(RowOfPr::NoRow),
                        several => return Ok(RowOfPr::OneOf(several.iter().map(|row| row.id().to_owned()).collect())),
                    };
                    let begins = row.cell().is_some_and(|cell| cell.begun_by(name));
                    if let Some(member) = roster.by_session(&self.session.id).filter(|_| begins) {
                        let taking = Taking {
                            member,
                            limits: &limits,
                            named: row.id(),
                            waits: None,
                        };
                        begun = Begun::of(self.take_in(write, task_id, &taking))?;
                    }
                    row.id().to_owned()
                }
            };
            if held != Some(&row) {
                let named = PrRow {
                    url: pr.clone(),
                    row: row.clone(),
                };
                self.append(write, task_id.as_str(), named.into(), None)?;
            }
            Ok(begun.row(row))
        })
    }
}
