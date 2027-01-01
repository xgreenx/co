//! The longest chain of pieces of work that wait for each other.

use std::{
    cmp::Reverse,
    collections::{
        BTreeMap,
        BTreeSet,
    },
    iter::successors,
};

/// The heaviest chain that ends with each piece, every piece by its place.
#[derive(Clone, Debug, Default)]
pub struct Chains(BTreeMap<usize, Longest>);

/// The heaviest chain that ends with one piece.
#[derive(Clone, Copy, Debug)]
struct Longest {
    /// What its pieces weigh together.
    weight: u32,
    /// The piece before the last; none where the chain is one piece.
    before: Option<usize>,
}

impl Chains {
    /// Those of the pieces in `order`, each of which stands there behind all that it waits for. `after` holds what the
    /// piece at each place waits for; what `order` leaves out is in no chain.
    pub fn of(
        after: &[BTreeSet<usize>],
        order: impl IntoIterator<Item = usize>,
        weight: impl Fn(usize) -> u32,
    ) -> Chains {
        let mut chains: BTreeMap<usize, Longest> = BTreeMap::new();
        for place in order {
            let ends = after[place]
                .iter()
                .filter_map(|last| Some((chains.get(last)?.weight, *last)));
            let longest = ends.max_by_key(|(weight, last)| (*weight, Reverse(*last)));
            let chain = Longest {
                weight: longest.map_or(0, |(weight, _)| weight) + weight(place),
                before: longest.map(|(_, last)| last),
            };
            chains.insert(place, chain);
        }
        Chains(chains)
    }

    /// The heaviest chain whose last piece is one of `among`, the first to start first; of two alike the one whose last
    /// piece has the lower place. Empty where none ends there.
    pub fn longest(&self, among: impl Fn(usize) -> bool) -> Vec<usize> {
        let ends = self.0.iter().filter(|(place, _)| among(**place));
        let end = ends.max_by_key(|(place, chain)| (chain.weight, Reverse(**place)));
        let mut chain: Vec<usize> = successors(end.map(|(place, _)| *place), |place| {
            self.0.get(place)?.before
        })
        .collect();
        chain.reverse();
        chain
    }
}
