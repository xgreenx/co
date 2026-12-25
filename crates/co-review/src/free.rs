//! The free rows a member can take now, over every open task, as `co take` lists them and as a member whose last row
//! ends hears them.

use std::collections::BTreeSet;
use std::fmt;

use co_core::{DecisionId, StaffLimits};
use co_store::roster::{Member, Session};
use co_store::store::ReadStore;
use co_store::task::{Task, Tasks as _};
use co_store::{Label, Row};

use crate::company::{Company, CompanyError};
use crate::last_row::Board;
use crate::take::{Taker, Takes as _};

/// A row of an open task that a member can start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FreeRow {
    /// The id of its task.
    pub task: String,
    /// The row.
    pub row: Row,
}

impl FreeRow {
    /// The free ones of `rows`, the unfinished rows of `task`'s plan, that `co take` gives `member`.
    pub(crate) fn among<'r>(
        member: &Member,
        rows: &'r [Row],
        task: &Task,
        limits: &StaffLimits,
    ) -> impl Iterator<Item = &'r Row> {
        let session = Session {
            id: member.session.clone(),
            claude: None,
        };
        let free = rows.iter().filter(|row| row.free_for().is_some());
        free.filter(move |row| {
            let taker = Taker {
                member,
                session: &session,
                limits,
            };
            task.take_refusal(&taker, row).is_none()
        })
    }
}

/// The command that takes it where it is free, its name and its first sentence.
impl fmt::Display for FreeRow {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (id, label) = (self.row.id(), Label::from(self.row.label.as_str()));
        let after_id = label.name.strip_prefix(id).unwrap_or(&label.name);
        let name = match after_id.trim_start_matches([':', '.', ' ']) {
            "" => &label.name,
            name => name,
        };
        write!(f, "`co take {} {id}`: {name}", self.task)?;
        match label.says {
            Some(says) => write!(f, ". {says}"),
            None => Ok(()),
        }
    }
}

/// The free rows of one member, the one to take first at the top.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FreeRows(pub Vec<FreeRow>);

impl fmt::Display for FreeRows {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.0.is_empty() {
            return f.write_str("No row is free for you now.");
        }
        f.write_str("Free for you, the one to take first at the top:")?;
        self.0.iter().try_for_each(|row| write!(f, "\n- {row}"))
    }
}

impl<S: AsRef<ReadStore>> Company<'_, S> {
    /// The free rows that `co take` gives `member` now and that wait for nothing: those citing a decision of `asked`
    /// first, then in the order of the company's list of tasks, each plan's as it has them.
    pub fn free_rows(&self, member: &Member, asked: &BTreeSet<DecisionId>) -> Result<FreeRows, CompanyError> {
        let limits = self.build.limits()?;
        let store = self.store.as_ref();
        let snapshot = store.snapshot()?;
        // Whose the rows are says nothing of the free ones.
        let listing = snapshot.tasks()?;
        let told = self.questions_of(&listing.tasks)?;
        let board = Board::of(&[], listing, |id| snapshot.planned(id), store.now(), &told)?;
        let mut rows = board.free(member, &limits);
        rows.sort_by_key(|free| !asked.iter().any(|id| free.row.cites(*id)));
        Ok(FreeRows(rows))
    }
}
