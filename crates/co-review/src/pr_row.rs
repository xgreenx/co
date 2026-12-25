//! Which plan row a linked pull request is for: what tells the row that waits for a review from those left to start.

use std::fmt;

use co_core::{PrRow, PullRequestRef, Refusal, TaskId};
use co_store::Plan;
use co_store::task::{TaskFile, Tasks as _};

use crate::company::{Company, CompanyError};

/// The row a pull request is for, as far as the plan tells it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RowOfPr {
    /// This row, which the task's log holds.
    Named(String),
    /// One of these, the open rows of the member who linked it.
    OneOf(Vec<String>),
    /// None: that member has no open row in the task.
    NoRow,
}

/// An open row of a task's plan, which [`Company::open_row`] found there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenRow(String);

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
    /// The open row `named` of `task_id`'s plan. Refused where the plan has none, before anything is written.
    pub fn open_row(&self, task_id: &TaskId, named: &str) -> Result<OpenRow, CompanyError> {
        let rows = Plan::from(self.store.text(task_id.as_str(), TaskFile::Plan)?.as_str()).unfinished();
        if rows.iter().any(|row| row.id() == named) {
            return Ok(OpenRow(named.to_owned()));
        }
        let ids: Vec<&str> = rows.iter().map(|row| row.id()).collect();
        let ids = ids.join(", ");
        Err(Refusal::new(format!("{task_id} has no open row {named}; its open rows: {ids}.")).into())
    }

    /// Records which row of `task_id`'s plan `pr`, linked by this session's member, is for: `named`, or else the one
    /// recorded before, or the member's only open row there. A row recorded already is written no second time. Refused
    /// where the member's link does not stand.
    pub fn row_of(
        &mut self,
        task_id: &TaskId,
        pr: &PullRequestRef,
        named: Option<OpenRow>,
    ) -> Result<RowOfPr, CompanyError> {
        let store = self.store;
        store.write(|write| {
            let task = write.load(task_id.as_str())?;
            let member = task.member_id(&self.session.id);
            if task.prs.get(pr).is_none_or(|by| by != member) {
                return Err(Refusal::new(format!("{task_id} links no {pr} of yours.")).into());
            }
            let held = task.pr_rows.get(pr);
            let row = match named {
                Some(OpenRow(named)) => named,
                None => {
                    if let Some(held) = held {
                        return Ok(RowOfPr::Named(held.clone()));
                    }
                    let name = task.names.get(member).map_or("", String::as_str);
                    let plan = write.text(task_id.as_str(), TaskFile::Plan)?;
                    let own: Vec<String> = Plan::from(plan.as_str())
                        .unfinished()
                        .iter()
                        .filter(|row| row.owned_by(name))
                        .map(|row| row.id().to_owned())
                        .collect();
                    match <[String; 1]>::try_from(own) {
                        Ok([row]) => row,
                        Err(none) if none.is_empty() => return Ok(RowOfPr::NoRow),
                        Err(several) => return Ok(RowOfPr::OneOf(several)),
                    }
                }
            };
            if held != Some(&row) {
                let named = PrRow {
                    url: pr.clone(),
                    row: row.clone(),
                };
                self.append(write, task_id.as_str(), named.into(), None)?;
            }
            Ok(RowOfPr::Named(row))
        })
    }
}
