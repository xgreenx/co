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
    /// The time of its pieces by their points, also of those that are begun.
    pub minutes: Minutes,
    /// Whether the epic may take longer, as nobody can tell the time of all that it waits for: a piece has no time by its
    /// points, is on hold, is one of a paused epic, rests until the owner is asked about a point, waits for something that is
    /// no piece, or is one that the page never shows, or some never begin.
    pub at_least: bool,
    /// How many open pieces of the epic are in no chain, as they never begin: they wait for each other in a ring, for
    /// something that never comes, or for such a piece.
    pub stuck: usize,
}

impl Chain {
    /// That of each of `heads` with open pieces, by `times`. A piece that the page never shows is in none and in no number.
    pub(crate) fn each(
        heads: &[Head],
        lineup: &Lineup,
        reader: &Reader,
        times: Option<&Times>,
    ) -> BTreeMap<TaskId, Chain> {
        let mut pieces: Vec<(&Head, &Row)> = Vec::new();
        let mut hides: BTreeSet<&TaskId> = BTreeSet::new();
        for head in heads {
            let rows = lineup.now.rows(head.id.as_str()).iter();
            for row in rows.filter(|row| row.open()) {
                let texts = [head.id.as_str(), &row.line];
                match reader.screen.names(texts, &head.repos) {
                    true => drop(hides.insert(&head.id)),
                    false => pieces.push((head, row)),
                }
            }
        }
        let time = |row: &Row| times?.time(row.points?);
        let mut places: HashMap<(&TaskId, &str), Vec<usize>> = HashMap::new();
        for (place, (head, row)) in pieces.iter().enumerate() {
            places.entry((&head.id, row.id())).or_default().push(place);
        }

        let mut after: Vec<BTreeSet<usize>> = Vec::with_capacity(pieces.len());
        let mut never: BTreeSet<usize> = BTreeSet::new();
        // Those whose own end nobody can tell.
        let mut vague: BTreeSet<usize> = BTreeSet::new();
        let mut behind: Vec<Vec<usize>> = vec![Vec::new(); pieces.len()];
        for (place, (head, row)) in pieces.iter().enumerate() {
            let needed = lineup.now.awaited(&head.id, row);
            let found = needed.iter().map(|one| match &one.need.what {
                What::Row { task, id } => {
                    places.get(&(task.as_ref().unwrap_or(&head.id), id.as_str()))
                }
                _ => None,
            });
            let found: Vec<Option<&Vec<usize>>> = found.collect();
            let rests = row.on_hold().is_some()
                || head.paused.is_some()
                || lineup.now.rests(&head.id, row);
            if time(row).is_none() || rests || found.contains(&None) {
                vague.insert(place);
            }
            let before: BTreeSet<usize> =
                found.into_iter().flatten().flatten().copied().collect();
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
            time(pieces[place].1).map_or(1, |Minutes(minutes)| minutes.max(1))
        };
        let chains = Chains::of(&after, order, weight);
        let mut each = BTreeMap::new();
        for head in heads {
            let own = |place: usize| pieces[place].0.id == head.id;
            let all: Vec<usize> = (0..pieces.len()).filter(|place| own(*place)).collect();
            if all.is_empty() {
                continue;
            }
            let stuck = all.iter().filter(|place| !begun.contains(place)).count();
            let chain = chains.longest(own);
            let minutes = chain.iter().filter_map(|place| time(pieces[*place].1));
            let minutes = Minutes(minutes.map(|Minutes(minutes)| minutes).sum());
            // All that it waits for, its own pieces among them.
            let mut waits: BTreeSet<usize> = BTreeSet::new();
            let mut next = all;
            while let Some(place) = next.pop() {
                if waits.insert(place) {
                    next.extend(&after[place]);
                }
            }
            each.insert(
                head.id.clone(),
                Chain {
                    pieces: chain.len(),
                    elsewhere: chain.iter().filter(|place| !own(**place)).count(),
                    minutes,
                    at_least: stuck > 0
                        || hides.contains(&head.id)
                        || !waits.is_disjoint(&vague),
                    stuck,
                },
            );
        }
        each
    }
}
