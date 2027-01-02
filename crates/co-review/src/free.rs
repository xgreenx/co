//! The free rows a member can take now, over every open task, as `co take` lists them and as a member whose last row
//! ends hears them.

use std::{
    fmt,
    sync::Arc,
};

use co_core::{
    Refusal,
    StaffLimits,
    daemon::Route,
};
use co_ledger::decisions::OrderWords;
use co_store::{
    Label,
    OwnerCell,
    Plan,
    Row,
    order::Subtask,
    roster::{
        Member,
        Roster,
        Session,
    },
    store::ReadStore,
    task::Task,
};
use jiff::Timestamp;

use crate::{
    at_rest::Moves,
    company::{
        Company,
        CompanyError,
    },
    last_row::{
        Board,
        Open,
    },
    take::{
        Taker,
        Takes as _,
    },
};

/// `rows.free`: the [`FreeRows`] of the caller as the lines it reads, from the plans the daemon keeps.
pub struct FreeRoute;

impl Route for FreeRoute {
    const NAME: &'static str = "rows.free";
    type Ask = ();
    type Answer = String;
    const WRITES: bool = false;
}

/// A row of an open task that a member can start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FreeRow {
    /// The id of its task.
    pub task: String,
    /// The row.
    pub row: Row,
    /// What [`Task::reopened`] says of it; none for one that somebody is about to take.
    pub reopened: Option<String>,
}

impl FreeRow {
    /// Its name across all tasks.
    pub(crate) fn subtask(&self) -> Result<Subtask, Refusal> {
        Ok(Subtask {
            task: self.task.parse().map_err(Refusal::of)?,
            row: self.row.id().to_owned(),
        })
    }

    /// `row` of `task`.
    pub fn of(task: &Task, row: &Row) -> FreeRow {
        FreeRow {
            task: task.id.clone(),
            row: row.clone(),
            reopened: task.reopened(row.id()),
        }
    }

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

/// The command that takes it where it is free, its name, its first sentence, and what a member found that opened it
/// again.
impl fmt::Display for FreeRow {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (id, label) = (self.row.id(), Label::from(self.row.label.as_str()));
        let after_id = label.name.strip_prefix(id).unwrap_or(&label.name);
        let name = match after_id.trim_start_matches([':', '.', ' ']) {
            "" => &label.name,
            name => name,
        };
        write!(f, "`co take {} {id}`: {name}", self.task)?;
        if let Some(says) = label.says {
            write!(f, ". {says}")?;
        }
        match &self.reopened {
            Some(reopened) => write!(f, " ({reopened})"),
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
            Some(member) => {
                write!(f, "\n- {row} (It names {member}, who has not begun it.)")
            }
            None => write!(f, "\n- {row}"),
        })
    }
}

impl<S: AsRef<ReadStore>> Company<'_, S> {
    /// `staff` where a take gives a row that names a member who has not begun it to the others of its role too.
    pub(crate) fn sharing<'r>(
        &self,
        staff: &'r Roster,
        now: Timestamp,
    ) -> Option<&'r Roster> {
        self.config.routing.frees_named_rows(now).then_some(staff)
    }

    /// The rows that `co take` gives `member` now, whose own rows `moves` goes on with, that wait for nothing and may be
    /// offered: the free ones before those that name another member; of each, in the one order of
    /// [`co_store::order::Orders::placed_all`].
    pub fn free_rows(
        &self,
        member: &Member,
        moves: &Moves,
    ) -> Result<FreeRows, CompanyError> {
        let limits = self.build.limits_by(&self.config.routing)?;
        let store = self.store.as_ref();
        let snapshot = store.snapshot()?;
        let open = Open::of(&snapshot)?;
        let told = self.questions_of(open.tasks())?;
        let roster = store.roster()?;
        let needs = self.offer_needs(store, &open);
        let plan = |id: &str| Ok(Arc::new(Plan::from(snapshot.planned(id)?.as_str())));
        let word = OrderWords::read(
            self.config.routing.asks_word,
            self.build,
            store,
            store.now(),
        )?;
        let board = Board::of(self.crew(&roster), open, plan, &told, &word)?
            .offering(needs)
            .told(self.stages.stages());
        let mut rows =
            board.free(member, &limits, self.sharing(&roster, store.now()), moves);
        rows.sort_by_key(|free| free.meant_for().is_some());
        Ok(FreeRows(rows))
    }
}
