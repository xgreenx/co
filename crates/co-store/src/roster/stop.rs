//! The owner's hold read row by row: a hold with excepted rows and tasks stops the company's work but for them; nothing
//! else is offered, taken, freed, asked about as quiet or merged while it stands. A hold without exceptions stops every
//! turn.

use std::collections::BTreeSet;
use std::time::Duration;

use co_core::{At, PullRequestRef, Refusal};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use super::{Hold, Roster, RosterError};
use crate::task::{Task, Tasks};

/// What goes on while the owner's hold stands: rows, each `T-0001/Row`, and whole tasks, each `T-0001`, whose rows
/// written later go on too. A row of a task that goes on whole is not named beside it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "BTreeSet<String>", into = "BTreeSet<String>")]
pub struct Except(BTreeSet<String>);

impl From<BTreeSet<String>> for Except {
    fn from(mut named: BTreeSet<String>) -> Except {
        let whole: BTreeSet<String> = named.iter().filter(|name| !name.contains('/')).cloned().collect();
        named.retain(|name| name.split_once('/').is_none_or(|(task, _)| !whole.contains(task)));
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
    fn lets(&self, task: &str, row: &str) -> bool {
        self.whole(task) || self.0.contains(&format!("{task}/{row}"))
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

    /// Whether all that goes on here goes on under `other` too.
    pub(crate) fn within(&self, other: &Except) -> bool {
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
    /// Whether it held `row` of `task` while it stood.
    pub fn holds(&self, task: &str, row: &str) -> bool {
        !self.except.lets(task, row)
    }

    /// Whether it held every row of `task` while it stood.
    pub fn holds_all(&self, task: &str) -> bool {
        !self.except.touches(task)
    }
}

impl Hold {
    /// Whether it holds `row` of `task`: every row but an excepted one or one of an excepted task.
    pub fn holds(&self, task: &str, row: &str) -> bool {
        !self.except.lets(task, row)
    }

    /// Whether it holds every row of `task`.
    pub fn holds_all(&self, task: &str) -> bool {
        !self.except.touches(task)
    }

    /// Whether it stops a pull request of `task` linked for `rows`: unless the whole task goes on, or it names at least
    /// one row and each is excepted, so a request linked for no row waits too.
    pub fn holds_request(&self, task: &str, rows: &[String]) -> bool {
        !self.except.whole(task) && (rows.is_empty() || rows.iter().any(|row| self.holds(task, row)))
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

    /// Whether a hold stops `row` of `task`; an unread staff log stops every row.
    pub fn holds(&self, task: &str, row: &str) -> bool {
        match self {
            Standing::Going => false,
            Standing::Held(hold) => hold.holds(task, row),
            Standing::Unread(_) => true,
        }
    }

    /// Whether a hold stops a pull request of `task` linked for `rows` ([`Hold::holds_request`]).
    pub fn holds_request(&self, task: &str, rows: &[String]) -> bool {
        match self {
            Standing::Going => false,
            Standing::Held(hold) => hold.holds_request(task, rows),
            Standing::Unread(_) => true,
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

    /// The hold that stops the merge of `pr`, a pull request of `task`, while one stands ([`Hold::holds_request`]).
    pub fn hold_of_merge(&self, task: &Task, pr: &PullRequestRef) -> Option<&Hold> {
        let rows = task.pr_rows.get(pr).map_or(&[][..], Vec::as_slice);
        self.hold.as_ref().filter(|hold| hold.holds_request(&task.id, rows))
    }

    /// Refused where a stop holds one of `dropped`, rows of `task` that `pr` is for: without it the request could merge
    /// with that row's work in it.
    pub fn keeps_rows<'r>(
        &self,
        task: &Task,
        pr: &PullRequestRef,
        mut dropped: impl Iterator<Item = &'r String>,
    ) -> Result<(), Refusal> {
        let held = self.hold.as_ref();
        match held.and_then(|hold| Some((hold, dropped.find(|row| hold.holds(&task.id, row))?))) {
            Some((hold, row)) => Err(Refusal::new(format!(
                "{pr} stays for row {row} of {}, since all work is {hold}.",
                task.id
            ))),
            None => Ok(()),
        }
    }

    /// How long holds stopped `row` of `task` between `from` and `to`, the one that stands counted to `to`.
    pub fn held_for(&self, task: &str, row: &str, from: Timestamp, to: Timestamp) -> Duration {
        let standing = self
            .hold
            .iter()
            .filter(|hold| hold.holds(task, row))
            .filter_map(|_| self.stretch.map(|began| (Timestamp::from(began), to)));
        let ended = self
            .ended_holds
            .iter()
            .filter(|ended| ended.holds(task, row))
            .map(|ended| (Timestamp::from(ended.began), Timestamp::from(ended.ended)));
        ended
            .chain(standing)
            .filter_map(|(began, ended)| Duration::try_from(ended.min(to).duration_since(began.max(from))).ok())
            .sum()
    }
}
