//! The order of the runs that wait, in which the parts of one measurement let others go between them.

use jiff::{SignedDuration, Timestamp};

use crate::entry::{Entry, State};
use crate::runs::Seen;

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
                State::Waiting | State::AtLock | State::Running | State::Died { building: true } => None,
                // It never had its turn, or nobody knows how long it had it.
                State::Out { .. } | State::Died { building: false } => continue,
            };
            parts.push(entry, over.map(Timestamp::from));
        }
        parts
    }

    /// Those among `seen`, and `waiting`.
    pub(crate) fn beside<'s>(waiting: &Entry, seen: impl IntoIterator<Item = &'s Seen>) -> Parts {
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

    /// Whether an earlier run of its owner that goes alone was not over [`GAP`] before `entry` was added. That moment is
    /// fixed, so two runs that wait never each find the other ahead.
    pub(crate) fn further(&self, entry: &Entry) -> bool {
        let since = Timestamp::from(entry.added).checked_sub(GAP).unwrap_or(Timestamp::MIN);
        let earlier = |run: &Alone| {
            run.owner == entry.what.owner && run.id < entry.id && run.over.is_none_or(|over| over > since)
        };
        entry.what.alone && self.0.iter().any(earlier)
    }
}
