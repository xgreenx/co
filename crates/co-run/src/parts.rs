//! The order of the runs that wait, in which the parts of one measurement let others go between them, and a few named tests go
//! before whole suites on another machine.

use std::collections::BTreeMap;

use co_core::At;
use jiff::{
    SignedDuration,
    Timestamp,
};

use crate::{
    entry::{
        Entry,
        State,
    },
    runs::Seen,
};

/// So long after a run that went alone its owner's next one is still a part of the same work.
const GAP: SignedDuration = SignedDuration::from_mins(10);

/// After so many short runs that passed it on another machine, a long one goes before the next short one.
const PASSED: usize = 3;

/// What the runs that went say of those that wait.
#[derive(Debug, Default)]
pub struct Parts {
    /// Those that go alone, which say of a waiting one whether it is a further part.
    alone: Vec<Alone>,
    /// Those that had their turn on another machine, which say how many short ones passed a waiting one.
    begun: Vec<Begun>,
}

/// A run that had its turn on another machine.
#[derive(Debug)]
struct Begun {
    id: u64,
    at: Timestamp,
    is_short: bool,
}

/// Which runs go first on another machine, in this order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Pace {
    /// A long one that [`PASSED`] short ones passed.
    Due,
    /// A short one.
    Short,
    /// Any other.
    Long,
}

/// A waiting run, as the order of the turns on another machine sees it.
struct Waits<'e> {
    entry: &'e Entry,
    /// Whether it goes behind those with a reason to go in front.
    is_behind: bool,
    is_short: bool,
    /// How many short runs that were added after it went since a long one did.
    passed: usize,
}

/// A run that goes alone.
#[derive(Debug)]
struct Alone {
    owner: String,
    id: u64,
    /// When it was over; none while it waits or runs.
    over: Option<Timestamp>,
}

impl Parts {
    /// Those among `seen`.
    pub fn of<'s>(seen: impl IntoIterator<Item = &'s Seen>) -> Parts {
        let mut parts = Parts::default();
        for Seen { entry, state, .. } in seen {
            parts.begun.extend(Begun::of(entry));
            let over = match state {
                State::Ended(_) => entry.ended,
                State::Out { out, .. } if entry.started.is_some() => Some(out.at),
                State::Waiting
                | State::AtLock
                | State::Running
                | State::Died { building: true } => None,
                // It never had its turn, or nobody knows how long it had it.
                State::Out { .. } | State::Died { building: false } => continue,
            };
            parts.push(entry, over.map(Timestamp::from));
        }
        parts
    }

    /// Those among `seen`, and `waiting`.
    pub(crate) fn beside<'s>(
        waiting: &Entry,
        seen: impl IntoIterator<Item = &'s Seen>,
    ) -> Parts {
        let mut parts = Parts::of(seen);
        parts.push(waiting, None);
        parts
    }

    fn push(&mut self, entry: &Entry, over: Option<Timestamp>) {
        if entry.what.alone {
            self.alone.push(Alone {
                owner: entry.what.owner.clone(),
                id: entry.id,
                over,
            });
        }
    }

    /// The place of a waiting run, the lowest first: those with a reason to go in front, then by number. A further part
    /// goes by its number alone, behind each run added before it.
    pub fn place(&self, entry: &Entry) -> (bool, u64) {
        (entry.what.front.is_none() || self.further(entry), entry.id)
    }

    /// Those of `waiting` in the order of their turns on another machine, whose places are apart from each other: a free one
    /// goes to a run with a reason to go in front, then to a short one, then to the member with the fewest runs `going` there,
    /// then by number. After [`PASSED`] short ones the next is a long one that they passed. One
    /// that nobody waits for goes behind all others and counts for no member.
    pub fn fair<'e>(
        &self,
        going: impl IntoIterator<Item = &'e Entry>,
        waiting: impl IntoIterator<Item = &'e Entry>,
    ) -> Vec<&'e Entry> {
        let mut has: BTreeMap<&str, usize> = BTreeMap::new();
        for entry in going.into_iter().filter(|run| run.what.is_awaited()) {
            *has.entry(&entry.what.owner).or_default() += 1;
        }
        let mut waiting: Vec<_> =
            waiting.into_iter().map(|entry| self.waits(entry)).collect();
        let mut turns = Vec::with_capacity(waiting.len());
        // Each turn counts for the next one, as if that run went already.
        while let Some(next) = (0..waiting.len()).min_by_key(|at| waiting[*at].turn(&has))
        {
            let gone = waiting.swap_remove(next);
            *has.entry(&gone.entry.what.owner).or_default() += 1;
            if gone.entry.what.is_awaited() {
                for left in &mut waiting {
                    left.let_by(gone.entry.id, gone.is_short);
                }
            }
            turns.push(gone.entry);
        }
        turns
    }

    fn waits<'e>(&self, entry: &'e Entry) -> Waits<'e> {
        let (is_behind, _) = self.place(entry);
        let long = self.begun.iter().filter(|run| !run.is_short);
        let long = long.map(|run| run.at).max();
        let passed = self.begun.iter().filter(|run| {
            run.is_short && run.id > entry.id && long.is_none_or(|long| run.at > long)
        });
        Waits {
            entry,
            is_behind,
            is_short: entry.is_short(),
            passed: passed.count(),
        }
    }

    /// Whether an earlier run of its owner that goes alone was not over [`GAP`] before `entry` was added. That moment is
    /// fixed, so two runs that wait never each find the other ahead.
    pub(crate) fn further(&self, entry: &Entry) -> bool {
        let earlier = |run: &Alone| {
            run.owner == entry.what.owner && run.id < entry.id && run.reaches(entry.added)
        };
        entry.what.alone && self.alone.iter().any(earlier)
    }

    /// Whether one of them may change the place of a run that is added at `added` or later: make it a further part, or tell
    /// how many short runs passed it.
    pub(crate) fn reach(&self, added: At) -> bool {
        self.alone.iter().any(|run| run.reaches(added))
            || self.begun.iter().any(|run| run.at >= added.into())
    }
}

impl Begun {
    /// `entry`, where it had its turn there and somebody waits for it.
    fn of(entry: &Entry) -> Option<Begun> {
        let at = entry.started.filter(|_| entry.counts_there())?;
        Some(Begun {
            id: entry.id,
            at: at.into(),
            is_short: entry.is_short(),
        })
    }
}

impl<'e> Waits<'e> {
    /// Its place among those that wait, the lowest first, while each member `has` so many runs there.
    fn turn(&self, has: &BTreeMap<&str, usize>) -> (bool, bool, Pace, usize, u64) {
        let Entry { id, what, .. } = self.entry;
        let pace = match self.is_short {
            true => Pace::Short,
            false if self.passed >= PASSED && self.entry.goes_by_length() => Pace::Due,
            false => Pace::Long,
        };
        let has = has.get(what.owner.as_str()).copied().unwrap_or_default();
        (self.is_behind, !what.is_awaited(), pace, has, *id)
    }

    /// Counts that run `id` goes before it.
    fn let_by(&mut self, id: u64, is_short: bool) {
        match is_short {
            true => self.passed += usize::from(id > self.entry.id),
            false => self.passed = 0,
        }
    }
}

impl Alone {
    /// Whether it was not over [`GAP`] before `added`.
    fn reaches(&self, added: At) -> bool {
        let since = Timestamp::from(added)
            .checked_sub(GAP)
            .unwrap_or(Timestamp::MIN);
        self.over.is_none_or(|over| over > since)
    }
}
