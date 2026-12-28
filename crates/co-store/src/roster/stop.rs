//! The owner's hold read row by row: a hold with excepted rows and tasks stops the company's work but for them; nothing
//! else is offered, taken, freed, asked about as quiet or merged while it stands, but the review of a request from
//! outside the company. A hold without exceptions stops every turn.

use std::{
    collections::BTreeSet,
    ops::Range,
};

use co_core::{
    At,
    ChangeName,
    NamesChange,
    PullRequestRef,
    Refusal,
};
use jiff::Timestamp;
use serde::{
    Deserialize,
    Serialize,
};

use super::{
    Hold,
    Roster,
    RosterError,
};
use crate::{
    plan::Row,
    task::{
        Named as _,
        Of,
        Task,
        Tasks,
    },
};

/// What goes on while the owner's hold stands: rows, each `T-0001/Row`, and whole tasks, each `T-0001`, whose rows
/// written later go on too. A row of a task that goes on whole is not named beside it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "BTreeSet<String>", into = "BTreeSet<String>")]
pub struct Except(BTreeSet<String>);

impl From<BTreeSet<String>> for Except {
    fn from(mut named: BTreeSet<String>) -> Except {
        let whole: BTreeSet<String> = named
            .iter()
            .filter(|name| !name.contains('/'))
            .cloned()
            .collect();
        named.retain(|name| {
            name.split_once('/')
                .is_none_or(|(task, _)| !whole.contains(task))
        });
        Except(named)
    }
}

impl From<Except> for BTreeSet<String> {
    fn from(except: Except) -> BTreeSet<String> {
        except.0
    }
}

impl<const N: usize> From<[String; N]> for Except {
    fn from(named: [String; N]) -> Except {
        named.into_iter().collect()
    }
}

impl FromIterator<String> for Except {
    fn from_iter<I: IntoIterator<Item = String>>(named: I) -> Except {
        Except::from(named.into_iter().collect::<BTreeSet<_>>())
    }
}

impl Except {
    /// Whether nothing goes on.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The tasks and rows as they are named, in order.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.0.iter().map(String::as_str)
    }

    /// Whether `task` goes on whole.
    fn whole(&self, task: &str) -> bool {
        self.0.contains(task)
    }

    /// Whether `row` of `task` goes on, by its own name or with its whole task.
    pub fn lets(&self, task: &str, row: &str) -> bool {
        self.whole(task) || self.0.contains(&format!("{task}/{row}"))
    }

    /// Whether a pull request of `task` linked for `rows` goes on: with its whole task, or where it names at least one row
    /// and each goes on, so a request linked for no row waits too.
    fn lets_request(&self, task: &str, rows: &[String]) -> bool {
        self.whole(task)
            || (!rows.is_empty() && rows.iter().all(|row| self.lets(task, row)))
    }

    /// Whether a hold with these exceptions stops the work of `row` of `task`.
    fn stops(&self, task: &Task, row: &Row) -> bool {
        !self.lets(&task.id, row.id()) && (self.is_empty() || !task.reviews_outside(row))
    }

    /// Whether something of `task` goes on.
    fn touches(&self, task: &str) -> bool {
        self.whole(task) || self.rows_of(task).next().is_some()
    }

    /// The rows of `task` named one by one.
    fn rows_of<'e>(&'e self, task: &'e str) -> impl Iterator<Item = &'e str> {
        self.names()
            .filter_map(move |named| named.strip_prefix(task)?.strip_prefix('/'))
    }

    /// What goes on here, and what `more` names beside it.
    pub(crate) fn with(&self, more: &Except) -> Except {
        self.0.union(&more.0).cloned().collect()
    }

    /// Whether all that goes on here goes on under `other` too.
    pub fn within(&self, other: &Except) -> bool {
        self.names().all(|named| match named.split_once('/') {
            Some((task, row)) => other.lets(task, row),
            None => other.whole(named),
        })
    }
}

/// A hold that was lifted: what it excepted, when it began and when it ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EndedHold {
    /// When it began.
    pub began: At,
    /// When it was lifted.
    pub ended: At,
    /// The rows and tasks that went on while it stood.
    pub except: Except,
}

impl EndedHold {
    /// Whether it stopped the work of `row` of `task` while it stood, as [`Hold::stops`] says.
    pub fn stops(&self, task: &Task, row: &Row) -> bool {
        self.except.stops(task, row)
    }

    /// Whether it stopped a pull request of `task` linked for `rows` while it stood.
    pub fn holds_request(&self, task: &str, rows: &[String]) -> bool {
        !self.except.lets_request(task, rows)
    }

    /// Whether it held every row of `task` while it stood.
    pub fn holds_all(&self, task: &str) -> bool {
        !self.except.touches(task)
    }
}

impl Roster {
    /// When a hold of the owner's stopped `row` of `task`; one that stands has no end yet.
    pub fn held_times(&self, task: &Task, row: &Row) -> Vec<Range<Timestamp>> {
        let ended = self.ended_holds.iter().filter(|hold| hold.stops(task, row));
        let stands = self.hold.iter().filter(|hold| hold.stops(task, row));
        ended
            .map(|hold| hold.began.into()..hold.ended.into())
            .chain(stands.map(|hold| hold.at.into()..Timestamp::MAX))
            .collect()
    }
}

impl Roster {
    /// Who goes on with the pull request `pr`, by session and name: the member that linked it to one of the `open`
    /// tasks. None for one that no such task links or that somebody outside the company opened, and where the task is
    /// paused or a hold of the owner's stops the request.
    pub fn goes_on<'t>(
        &self,
        open: impl IntoIterator<Item = &'t Task>,
        pr: &PullRequestRef,
    ) -> Option<(&'t str, &'t str)> {
        open.into_iter().find_map(|task| {
            let member = task.self_reviewer(pr)?;
            let stops =
                |hold: &Hold| hold.holds_request(&task.id, task.rows_of(pr, Of::Any));
            let rests = task.paused.is_some() || self.hold.as_ref().is_some_and(stops);
            let name = task.names.get(member).map_or(member, String::as_str);
            (!rests).then_some((member, name))
        })
    }
}

impl Hold {
    /// Whether it holds the row of `task` that is named `row`: every row but an excepted one or one of an excepted task.
    /// [`Hold::stops`] says it of a row at hand, whose work may be a review that goes on.
    pub fn holds(&self, task: &str, row: &str) -> bool {
        !self.except.lets(task, row)
    }

    /// Whether it holds every row of `task`.
    pub fn holds_all(&self, task: &str) -> bool {
        !self.except.touches(task)
    }

    /// Whether it stops a pull request of `task` linked for `rows`, by [`Except::lets_request`].
    pub fn holds_request(&self, task: &str, rows: &[String]) -> bool {
        !self.except.lets_request(task, rows)
    }

    /// Whether it stops the work of `row` of `task`: every row but an excepted one, one of an excepted task, and the
    /// review of a request that someone outside the company opened, which only a stop of every turn holds.
    pub fn stops(&self, task: &Task, row: &Row) -> bool {
        self.except.stops(task, row)
    }

    /// Whether it stops the reviews of a pull request of `task` linked for `rows`: as [`Hold::holds_request`] says, but
    /// for one opened `outside` the company, whose reviews only a stop of every turn holds.
    pub fn stops_reviews(&self, task: &str, rows: &[String], outside: bool) -> bool {
        self.holds_request(task, rows) && (self.of_every_turn() || !outside)
    }

    /// The rows of `task` it names one by one to go on.
    pub fn going<'h>(&'h self, task: &'h str) -> impl Iterator<Item = &'h str> {
        self.except.rows_of(task)
    }

    /// Whether it stops every turn: a hold that excepts nothing.
    pub fn of_every_turn(&self) -> bool {
        self.except.is_empty()
    }
}

/// Where the company's work stands for a reader: going, held, or not known because the staff log does not read, which
/// counts as held.
#[derive(Debug)]
pub enum Standing {
    /// No hold stands.
    Going,
    /// The owner's hold stands.
    Held(Hold),
    /// The staff log does not read.
    Unread(RosterError),
}

impl Standing {
    /// Where the work of the store's company stands now.
    pub fn of(tasks: &(impl Tasks + ?Sized)) -> Standing {
        match Roster::of(tasks) {
            Ok(roster) => roster.hold.map_or(Standing::Going, Standing::Held),
            Err(error) => Standing::Unread(error),
        }
    }

    /// Why `row` of `task` waits, in a line; none where nothing holds it.
    pub fn refusal(&self, task: &str, row: &str) -> Option<Refusal> {
        match self {
            Standing::Going => None,
            Standing::Held(hold) => hold.holds(task, row).then(|| Refusal::of(hold)),
            Standing::Unread(error) => Some(Refusal::new(format!(
                "the staff log does not read, so work counts as held: {error}"
            ))),
        }
    }
}

impl Roster {
    /// The hold that stops every turn, while one stands: messages, rings, runs, the daemon's duties and Docker's machine
    /// wait for it. A hold that excepts rows stops work row by row instead.
    pub fn full_hold(&self) -> Option<&Hold> {
        self.hold.as_ref().filter(|hold| hold.of_every_turn())
    }

    /// The hold that stops the merge of `pr`, while one stands: where it holds the request for the rows of any of `tasks`
    /// ([`Hold::holds_request`]), or no open one of them has it.
    pub fn hold_of_merge<'t>(
        &self,
        tasks: impl IntoIterator<Item = &'t Task>,
        pr: &impl NamesChange,
    ) -> Option<&Hold> {
        let hold = self.hold.as_ref()?;
        let mut named = tasks.rows_for(pr).peekable();
        let held = named.peek().is_none()
            || named.any(|(task, rows)| hold.holds_request(&task.id, rows));
        held.then_some(hold)
    }

    /// Refused where a stop holds one of `dropped`, rows of `task` that `pr` is for: without it the request could merge
    /// with that row's work in it.
    pub fn keeps_rows<'r>(
        &self,
        task: &Task,
        pr: &ChangeName,
        mut dropped: impl Iterator<Item = &'r String>,
    ) -> Result<(), Refusal> {
        let held = self.hold.as_ref();
        match held
            .and_then(|hold| Some((hold, dropped.find(|row| hold.holds(&task.id, row))?)))
        {
            Some((hold, row)) => Err(Refusal::new(format!(
                "{pr} stays for row {row} of {}, since all work is {hold}.",
                task.id
            ))),
            None => Ok(()),
        }
    }
}
