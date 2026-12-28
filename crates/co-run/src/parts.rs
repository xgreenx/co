//! The order of the runs that wait, in which the parts of one measurement let others go between them.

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

/// The runs that go alone, which say of a waiting one whether it is a further part.
#[derive(Debug, Default)]
pub struct Parts(Vec<Alone>);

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
    /// goes to a run with a reason to go in front, then to the member with the fewest runs `going` there, then by number. One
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
        let mut turns: Vec<_> = waiting
            .into_iter()
            .map(|entry| {
                let (behind, id) = self.place(entry);
                ((behind, !entry.what.is_awaited(), id), entry)
            })
            .collect();
        turns.sort_unstable_by_key(|(place, _)| *place);
        // Each of a member's runs counts for its next one, as if it went already.
        let mut turns: Vec<_> = turns
            .into_iter()
            .map(|((behind, is_hint, id), entry)| {
                let has = has.entry(&entry.what.owner).or_default();
                *has += 1;
                ((behind, is_hint, *has, id), entry)
            })
            .collect();
        turns.sort_unstable_by_key(|(turn, _)| *turn);
        turns.into_iter().map(|(_, entry)| entry).collect()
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
