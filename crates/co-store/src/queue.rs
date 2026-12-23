//! The review queue: for each seat type, the PRs whose required review waits on it, the oldest wait first, and how
//! many no member holds, which the manager reads to hire reviewers.

use std::fmt;
use std::sync::Arc;

use co_core::daemon::{Route, Serves};
use co_core::{At, Group, StaffLimits};
use co_github::github::GitHub;
use co_github::{Carry, Known};
use indexmap::IndexMap;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::roster::{Roster, RosterError, Seating};
use crate::store::{Store, StoreError};
use crate::task::{Carries, Seated, Task, Tasks};

/// `store.queue`: `co queue` in either form.
pub struct QueueRoute;

impl Route for QueueRoute {
    const NAME: &'static str = "store.queue";
    type Ask = ();
    type Answer = Queue;
    const WRITES: bool = false;
}

/// Each seat type PRs wait on, the one with the oldest wait first.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Queue {
    /// One line per seat type.
    pub lines: Vec<Line>,
    /// The PRs in no line because GitHub did not tell which earlier verdicts count on them.
    #[serde(default)]
    pub unread: Vec<String>,
}

/// The PRs one seat type holds up.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Line {
    /// The roles any of whose members takes the seat.
    pub roles: Group,
    /// Each PR waiting on it, the oldest wait first.
    pub waiting: Vec<Wait>,
    /// How many of them no member holds.
    pub unheld: usize,
}

/// A PR waiting on a seat, and since when.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Wait {
    /// The PR's link.
    pub url: String,
    /// When the wait began, as its seat tells it.
    pub since: At,
}

/// Why the queue was not read.
#[derive(Debug, Error)]
pub enum QueueError {
    /// The staff log reads as no roster.
    #[error(transparent)]
    Roster(#[from] RosterError),
    /// The tasks could not be listed.
    #[error(transparent)]
    Store(#[from] StoreError),
}

impl Queue {
    /// The queue of `store`, its seats held by each task's members or else the standing staff, with the earlier heads
    /// `carry` hands to each PR's head; `limits` keep a standing member from the seats it never takes.
    pub fn read<C: Carries + ?Sized>(store: &Store, limits: &StaffLimits, carry: &mut C) -> Result<Queue, QueueError> {
        let standing = Roster::of(store)?.seating(limits);
        Queue::of(store, &standing, carry)
    }

    /// The seats waiting on each open task's PRs that neither merged nor closed, each held by the task's members or
    /// the standing members in `standing`, with the earlier heads `carry` hands to each PR's
    /// head. A done task's PRs wait on no one, as the board lists open tasks alone. A PR the carry cannot tell of is
    /// `unread`, never waiting on a seat that may have answered.
    pub fn of<C: Carries + ?Sized>(store: &Store, standing: &Seating, carry: &mut C) -> Result<Queue, QueueError> {
        let listing = store.tasks()?;
        let mut lines: IndexMap<Group, Line> = IndexMap::new();
        let mut unread = Vec::new();
        let open = || listing.tasks.iter().filter(|task| task.open());
        carry.expect(&open().flat_map(Task::unsettled).collect::<Vec<_>>());
        for task in open() {
            let mut turns = task.turns(carry);
            for url in task.unsettled() {
                let seats = match turns.seats(url, standing) {
                    Ok(seats) => seats,
                    Err(error) => {
                        tracing::warn!(%error, "co_store::queue::Queue::of: the seats the PR waits on are not known");
                        unread.push(url.to_owned());
                        continue;
                    }
                };
                for seat in seats {
                    if seat.state != Seated::Waiting {
                        continue;
                    }
                    let line = lines.entry(seat.group.clone()).or_insert_with(|| Line {
                        roles: seat.group,
                        waiting: Vec::new(),
                        unheld: 0,
                    });
                    line.unheld += usize::from(seat.holders.is_empty());
                    line.waiting.push(Wait {
                        url: url.to_owned(),
                        since: seat.since,
                    });
                }
            }
        }
        let mut lines: Vec<Line> = lines.into_values().collect();
        for line in &mut lines {
            line.waiting.sort_by_key(|wait| wait.since);
        }
        lines.sort_by_key(|line| line.waiting.first().map(|oldest| oldest.since));
        Ok(Queue { lines, unread })
    }
}

/// The queue as a member reads it: a line per seat type with its count, its oldest wait and how many no member holds,
/// then each waiting PR; last, each PR not read.
impl fmt::Display for Queue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.lines.is_empty() && self.unread.is_empty() {
            return writeln!(f, "no PR waits on a review seat");
        }
        for line in &self.lines {
            write!(f, "{}: {} waiting", line.roles.join("/"), line.waiting.len())?;
            if let Some(oldest) = line.waiting.first() {
                write!(f, ", the oldest since {} ({})", oldest.since, oldest.url)?;
            }
            writeln!(f, ", {} with no holder", line.unheld)?;
            for wait in &line.waiting {
                writeln!(f, "  {}  since {}", wait.url, wait.since)?;
            }
        }
        for url in &self.unread {
            writeln!(f, "unread: {url}: GitHub did not tell which earlier verdicts count")?;
        }
        Ok(())
    }
}

/// The daemon's answer to [`QueueRoute`]: its store folded at each ask, with a carry of its own that reads GitHub.
pub struct Queues {
    /// The store.
    pub store: Arc<Store>,
    /// Where the carry reads each PR's merges.
    pub github: Arc<dyn GitHub + Send + Sync>,
    /// The parents the carry keeps between asks.
    pub known: Known,
    /// What the standing members never take.
    pub limits: StaffLimits,
}

impl Queues {
    /// The queue now, read with a carry of this ask's own.
    pub fn queue(&self) -> Result<Queue, QueueError> {
        let mut carry = Carry::new(self.github.as_ref(), self.known.clone(), Carry::monotonic());
        Queue::read(&self.store, &self.limits, &mut carry)
    }
}

impl Serves for Queues {
    type Route = QueueRoute;
    type Error = QueueError;

    fn serve(&self, (): ()) -> Result<Queue, QueueError> {
        self.queue()
    }
}
