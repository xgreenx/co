//! The free rows a member can take now, over every open task, as `co take` lists them and as a member whose last row
//! ends hears them.

use std::collections::BTreeSet;
use std::fmt;

use co_core::{DecisionId, StaffLimits};
use co_store::roster::{Member, Roster, Session};
use co_store::store::ReadStore;
use co_store::task::{Task, Tasks as _};
use co_store::{Label, OwnerCell, Row};
use jiff::Timestamp;

use crate::company::{Company, CompanyError};
use crate::last_row::{Board, Open};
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
    /// Its task and its id.
    pub(crate) fn id(&self) -> (String, String) {
        (self.task.clone(), self.row.id().to_owned())
    }

    /// The member its owner cell names, where nobody has begun it.
    pub(crate) fn meant_for(&self) -> Option<&str> {
        match self.row.cell() {
            Some(OwnerCell::Wish(name)) => Some(name),
            _ => None,
        }
    }

    /// Those of `rows`, the unfinished rows of `task`'s plan, that are free or, where `staff` is given, name another
    /// member, and that `co take` gives `member`.
    pub(crate) fn among<'r>(
        member: &Member,
        rows: &'r [Row],
        task: &Task,
        limits: &StaffLimits,
        staff: Option<&Roster>,
    ) -> impl Iterator<Item = &'r Row> {
        let session = Session {
            id: member.session.clone(),
            claude: None,
        };
        let free = rows.iter().filter(|row| match row.cell() {
            Some(OwnerCell::Wish(name)) => name != member.name,
            _ => row.free_for().is_some(),
        });
        free.filter(move |row| {
            let taker = Taker {
                member,
                session: &session,
                limits,
                staff,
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
        self.0.iter().try_for_each(|row| match row.meant_for() {
            Some(member) => write!(f, "\n- {row} (It names {member}, who has not begun it.)"),
            None => write!(f, "\n- {row}"),
        })
    }
}

impl<S: AsRef<ReadStore>> Company<'_, S> {
    /// `staff` where a take gives a row that names a member who has not begun it to the others of its role too.
    pub(crate) fn sharing<'r>(&self, staff: &'r Roster, now: Timestamp) -> Option<&'r Roster> {
        self.config.routing.frees_named_rows(now).then_some(staff)
    }

    /// The rows that `co take` gives `member` now, that wait for nothing and have points: the free ones before those that name another
    /// member; of each, in the one order of [`co_store::order::Orders::placed_all`]. As long as no order was written, those
    /// citing a decision of `asked` come first.
    pub fn free_rows(&self, member: &Member, asked: &BTreeSet<DecisionId>) -> Result<FreeRows, CompanyError> {
        let limits = self.build.limits()?;
        let store = self.store.as_ref();
        let snapshot = store.snapshot()?;
        let open = Open::of(&snapshot)?;
        let told = self.questions_of(open.tasks())?;
        let roster = Roster::of(store)?;
        let board = Board::of(self.crew(&roster), open, |id| snapshot.planned(id), store.now(), &told)?;
        let mut rows = board.free(member, &limits, self.sharing(&roster, store.now()));
        let recent = |free: &FreeRow| !board.ordered && asked.iter().any(|id| free.row.cites(*id));
        rows.sort_by_key(|free| (free.meant_for().is_some(), !recent(free)));
        Ok(FreeRows(rows))
    }
}
