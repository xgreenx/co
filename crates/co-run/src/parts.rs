//! The order of the runs that wait, in which the parts of one measurement let others go between them, and a few named tests go
//! before whole suites on another machine.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    num::NonZeroUsize,
};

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

/// So many short runs go on another machine before the next long one that waits there.
const PASSED: usize = 3;

/// The runs that go alone, which say of a waiting one whether it is a further part.
#[derive(Debug, Default)]
pub struct Parts(Vec<Alone>);

/// Which runs go first on another machine, in this order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Pace {
    /// The check of a push.
    Push,
    /// A short one whose turn is before the next long one.
    Short,
    Long,
    /// A short one that lets a long one go first.
    Yields,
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
            self.0.push(Alone {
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
    /// goes to a run with a reason to go in front, then to the check of a push, then to a short one, then to the member with the
    /// fewest runs `going` there, then by number. A short one lets long ones go first while more of those added before it wait
    /// than [`Parts::passes`] told it. One that nobody waits for goes behind all others. Neither that one nor the check of a
    /// push counts for a member, and the checks go by number among themselves.
    pub fn fair<'e>(
        &self,
        going: impl IntoIterator<Item = &'e Entry>,
        waiting: impl IntoIterator<Item = &'e Entry>,
    ) -> Vec<&'e Entry> {
        let mut has: BTreeMap<&str, usize> = BTreeMap::new();
        let counts = |run: &Entry| run.what.is_awaited() && !run.takes_next_place();
        for entry in going.into_iter().filter(|run| counts(run)) {
            *has.entry(&entry.what.owner).or_default() += 1;
        }
        let mut waiting: Vec<_> = waiting.into_iter().collect();
        let mut turns = Vec::with_capacity(waiting.len());
        // Each turn counts for the next one, as if that run went already.
        loop {
            let long: Vec<u64> = waiting
                .iter()
                .filter(|run| run.is_long())
                .map(|run| run.id)
                .collect();
            let turn = |entry: &Entry| {
                let before = long.iter().filter(|id| **id < entry.id).count();
                let pace = match entry.passes {
                    _ if entry.takes_next_place() => Pace::Push,
                    None => Pace::Long,
                    Some(passes) if before <= passes => Pace::Short,
                    Some(_) => Pace::Yields,
                };
                let has = has.get(entry.what.owner.as_str());
                let has = has.filter(|_| pace != Pace::Push).copied();
                let (is_behind, id) = self.place(entry);
                (
                    is_behind,
                    !entry.what.is_awaited(),
                    pace,
                    has.unwrap_or_default(),
                    id,
                )
            };
            let next = (0..waiting.len()).min_by_key(|at| turn(waiting[*at]));
            let Some(next) = next else {
                return turns;
            };
            let entry = waiting.swap_remove(next);
            if counts(entry) {
                *has.entry(&entry.what.owner).or_default() += 1;
            }
            turns.push(entry);
        }
    }

    /// Those of `seen` that wait for a place on another machine, in the order of their turns.
    pub fn turns_there<'s>(
        &self,
        seen: impl IntoIterator<Item = &'s Seen>,
    ) -> Vec<&'s Entry> {
        let there = seen.into_iter().filter(|seen| seen.state.open());
        let there = there.map(|seen| &seen.entry);
        let (going, waiting): (Vec<_>, Vec<_>) = there
            .filter(|entry| entry.what.takes_place_there())
            .partition(|entry| entry.started.is_some());
        self.fair(going, waiting)
    }

    /// Those of `waiting` that start now on another machine with so many `places`, in the order of their turns.
    pub(crate) fn next<'e>(
        &self,
        going: &[&'e Entry],
        waiting: impl IntoIterator<Item = &'e Entry>,
        places: NonZeroUsize,
    ) -> Vec<&'e Entry> {
        let free = places.get().saturating_sub(going.len());
        let mut folders: BTreeSet<_> = going
            .iter()
            .filter_map(|run| run.what.folder_there())
            .collect();
        let mut turns = self.fair(going.iter().copied(), waiting);
        // One run at a time has a folder there: a second one would hold a place and wait for it.
        turns.retain(|run| {
            run.what
                .folder_there()
                .is_none_or(|own| folders.insert(own))
        });
        turns.truncate(free);
        turns
    }

    /// How many of the long runs that wait on another machine among `seen` may still wait when a short one added now has its
    /// turn: [`PASSED`] short ones go before each of them. The run is told once and keeps it, so its place beside the others
    /// hangs on those that wait alone, and two of them never each find the other ahead.
    pub(crate) fn passes(seen: &[Seen]) -> usize {
        let there = || {
            seen.iter().filter(|run| {
                run.entry.what.takes_place_there() && run.entry.shut.is_none()
            })
        };
        let waiting = || there().filter(|run| run.waits()).map(|run| &run.entry);
        let long: Vec<u64> = waiting()
            .filter(|run| run.is_long())
            .map(|run| run.id)
            .collect();
        if !waiting().all(Entry::goes_by_length) {
            return long.len();
        }
        // How many short ones go before the first long one, before the second, and so on.
        let mut before = vec![0; long.len()];
        for run in there() {
            let Some(passes) = run.entry.passes else {
                continue;
            };
            let earlier = long.iter().filter(|id| **id < run.entry.id).count();
            let lets = match run.waits() {
                true => Some(earlier.saturating_sub(passes)),
                // One that had its turn counts while no long one has gone since.
                false => (run.entry.started.is_some() && earlier == passes).then_some(0),
            };
            let short = lets
                .filter(|_| earlier > 0)
                .and_then(|lets| before.get_mut(lets));
            short.into_iter().for_each(|short| *short += 1);
        }
        let lets = before.iter().position(|short| *short < PASSED);
        long.len() - lets.unwrap_or(long.len())
    }

    /// Whether an earlier run of its owner that goes alone was not over [`GAP`] before `entry` was added. That moment is
    /// fixed, so two runs that wait never each find the other ahead.
    pub(crate) fn further(&self, entry: &Entry) -> bool {
        let earlier = |run: &Alone| {
            run.owner == entry.what.owner && run.id < entry.id && run.reaches(entry.added)
        };
        entry.what.alone && self.0.iter().any(earlier)
    }

    /// Whether one of them may make a run that is added at `added` or later a further part.
    pub(crate) fn reach(&self, added: At) -> bool {
        self.0.iter().any(|run| run.reaches(added))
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
