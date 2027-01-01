//! The longest chain of open pieces that an epic waits for.

use std::collections::{
    BTreeMap,
    BTreeSet,
    HashMap,
};

use co_core::TaskId;
use co_ledger::{
    gripes::Minutes,
    times::Times,
};
use co_store::{
    Row,
    What,
    chain::Chains,
};
use serde::{
    Deserialize,
    Serialize,
};

use super::{
    Head,
    lineup::Lineup,
};
use crate::reader::Reader;

/// The open pieces that wait for each other and take the longest together, up to the last one of an epic: it cannot be
/// finished sooner, however many work on it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Chain {
    /// How many pieces it has.
    pub pieces: usize,
    /// How many of those belong to other epics.
    pub elsewhere: usize,
    /// The time of its pieces by their points.
    pub minutes: Minutes,
    /// How many of its pieces have no time, as they say no points or the settings give those none.
    pub without: usize,
    /// How many open pieces of the epic are in no chain, as they never begin: they wait for each other in a ring, for
    /// something that never comes, or for such a piece.
    pub stuck: usize,
}

impl Chain {
    /// That of each of `heads` with open pieces, by `times`. A piece that the page never shows is in none.
    pub(super) fn each(
        heads: &[Head],
        lineup: &Lineup,
        reader: &Reader,
        times: Option<&Times>,
    ) -> BTreeMap<TaskId, Chain> {
        let pieces: Vec<(&Head, &Row)> = heads
            .iter()
            .flat_map(|head| {
                let rows = lineup.now.rows(head.id.as_str()).iter();
                let shown = rows.filter(|row| {
                    row.open()
                        && !reader
                            .screen
                            .names([head.id.as_str(), &row.line], &head.repos)
                });
                shown.map(move |row| (head, row))
            })
            .collect();
        let mut places: HashMap<(&TaskId, &str), Vec<usize>> = HashMap::new();
        for (place, (head, row)) in pieces.iter().enumerate() {
            places.entry((&head.id, row.id())).or_default().push(place);
        }

        let mut after: Vec<BTreeSet<usize>> = Vec::with_capacity(pieces.len());
        let mut never: BTreeSet<usize> = BTreeSet::new();
        let mut behind: Vec<Vec<usize>> = vec![Vec::new(); pieces.len()];
        for (place, (head, row)) in pieces.iter().enumerate() {
            let needed = lineup.now.awaited(&head.id, row);
            let before: BTreeSet<usize> = needed
                .iter()
                .filter_map(|one| match &one.need.what {
                    What::Row { task, id } => {
                        places.get(&(task.as_ref().unwrap_or(&head.id), id.as_str()))
                    }
                    _ => None,
                })
                .flatten()
                .copied()
                .collect();
            for one in &before {
                behind[*one].push(place);
            }
            if needed.iter().any(|one| one.stands.never()) {
                never.insert(place);
            }
            after.push(before);
        }
        // Each piece once all that it waits for is there: one in a ring, and one behind it, never is.
        let mut left: Vec<usize> = after.iter().map(BTreeSet::len).collect();
        let begins = |place: &usize| !never.contains(place);
        let mut next: Vec<usize> = (0..pieces.len())
            .filter(|place| left[*place] == 0 && begins(place))
            .collect();
        let mut order = Vec::with_capacity(pieces.len());
        while let Some(place) = next.pop() {
            order.push(place);
            for &one in &behind[place] {
                left[one] -= 1;
                if left[one] == 0 && begins(&one) {
                    next.push(one);
                }
            }
        }

        let begun: BTreeSet<usize> = order.iter().copied().collect();
        // A piece without a time weighs a little, so that a chain of them shows too.
        let weight = |place: usize| {
            let points = pieces[place].1.points;
            let time = points.and_then(|points| times?.time(points));
            time.map_or(1, |Minutes(minutes)| minutes.max(1))
        };
        let chains = Chains::of(&after, order, weight);
        let mut each = BTreeMap::new();
        for head in heads {
            let own = |place: usize| pieces[place].0.id == head.id;
            let all = (0..pieces.len()).filter(|place| own(*place));
            let stuck = all.clone().filter(|place| !begun.contains(place)).count();
            if all.count() == 0 {
                continue;
            }
            let chain = chains.longest(own);
            let rows = || chain.iter().map(|place| pieces[*place].1);
            let given = times.map(|times| times.given(rows()));
            each.insert(
                head.id.clone(),
                Chain {
                    pieces: chain.len(),
                    elsewhere: chain.iter().filter(|place| !own(**place)).count(),
                    without: given
                        .as_ref()
                        .map_or(chain.len(), |given| given.without.len()),
                    minutes: given.map(|given| given.minutes).unwrap_or_default(),
                    stuck,
                },
            );
        }
        each
    }
}
