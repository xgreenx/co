//! The time in which a member could not work: it counts for no quiet of its rows.

use std::cmp;

use jiff::{
    SignedDuration,
    Timestamp,
};
use serde::{
    Deserialize,
    Serialize,
};

/// The company stands still where no member takes a step in any task for longer than this.
const STILL: SignedDuration = SignedDuration::from_hours(1);

/// The time from one moment to another.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
struct Stretch {
    from: Timestamp,
    to: Timestamp,
}

/// Stretches of time in which nobody, or one member, could work: oldest first, none touching another.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub(crate) struct Still(Vec<Stretch>);

impl Still {
    /// The stretches up to `now` without any of `steps`.
    pub(crate) fn between(
        steps: impl IntoIterator<Item = Timestamp>,
        now: Timestamp,
    ) -> Still {
        let mut steps: Vec<Timestamp> =
            steps.into_iter().filter(|step| *step < now).collect();
        steps.sort_unstable();
        // The last step alone has none after it.
        let ends = steps.iter().copied().skip(1).chain([now]);
        let stretches = steps
            .iter()
            .zip(ends)
            .map(|(from, to)| Stretch { from: *from, to });
        Still(
            stretches
                .filter(|one| one.to.duration_since(one.from) > STILL)
                .collect(),
        )
    }

    /// When the last stretch ends.
    pub(crate) fn end(&self) -> Option<Timestamp> {
        self.0.last().map(|last| last.to)
    }

    /// Adds the time from `from` to `to`.
    pub(crate) fn add(&mut self, from: Timestamp, to: Timestamp) {
        let mut new = Stretch { from, to };
        self.0.retain(|one| {
            let apart = one.to < new.from || new.to < one.from;
            if !apart {
                new = Stretch {
                    from: one.from.min(new.from),
                    to: one.to.max(new.to),
                };
            }
            apart
        });
        let place = self.0.partition_point(|one| *one < new);
        self.0.insert(place, new);
    }

    /// These stretches and those of `other`.
    pub(crate) fn and(&self, other: Option<&Still>) -> Still {
        let mut both = self.clone();
        for one in other.into_iter().flat_map(|other| &other.0) {
            both.add(one.from, one.to);
        }
        both
    }

    /// How much of the time from `from` to `to` lies outside.
    pub(crate) fn outside(&self, from: Timestamp, to: Timestamp) -> SignedDuration {
        let inside =
            |one: &Stretch| cmp::min(one.to, to).duration_since(cmp::max(one.from, from));
        let lost: SignedDuration = self
            .0
            .iter()
            .map(inside)
            .filter(SignedDuration::is_positive)
            .sum();
        to.duration_since(from) - lost
    }
}
