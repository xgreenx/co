//! What a piece of a program may ask for.

use std::{
    collections::BTreeSet,
    fmt::Debug,
};

use crate::Counts;

/// The two sizes that a piece is run at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sizes {
    /// The smaller one.
    pub few: usize,
    /// The larger one.
    pub many: usize,
}

impl Sizes {
    /// Far enough apart that one thing asked for in pages of a hundred still shows.
    pub const DEFAULT: Sizes = Sizes { few: 10, many: 300 };
}

impl Default for Sizes {
    fn default() -> Sizes {
        Sizes::DEFAULT
    }
}

/// A thing that a run asks for, `each` more for one more of what it works on.
#[derive(Clone, Copy, Debug)]
pub struct Grows<K> {
    /// What is counted.
    pub what: K,
    /// By how much it grows, rounded up; 0 for one that stays the same at each size.
    pub each: u64,
    /// Why it may, or what is wrong where it should not.
    pub why: &'static str,
}

/// What a piece of a program may ask for. What it does not name may not grow, and a repeat may not ask for it at all.
/// What it names has to be counted: a count of nothing says that the counter did not hear, not that nothing was asked.
#[derive(Clone, Copy, Debug)]
pub struct Line<K: 'static> {
    /// The piece, by its name.
    pub of: &'static str,
    /// What its first run may.
    pub first: &'static [Grows<K>],
    /// What a repeat may, before which nothing changed.
    pub again: &'static [Grows<K>],
}

impl<K: Ord + Debug> Line<K> {
    /// Fails unless the first run and the repeat asked for what the line says, `few` and `many` at the two `sizes`.
    #[track_caller]
    pub fn holds(&self, sizes: Sizes, few: &[Counts<K>; 2], many: &[Counts<K>; 2]) {
        self.passes(&self.broken(sizes, few, many));
    }

    /// [`Line::holds`] for a piece that has no repeat, such as a start.
    #[track_caller]
    pub fn holds_first(&self, sizes: Sizes, few: &Counts<K>, many: &Counts<K>) {
        self.passes(&self.broken_first(sizes, few, many));
    }

    /// Where a first run asked for something else than the line says.
    pub fn broken_first(
        &self,
        sizes: Sizes,
        few: &Counts<K>,
        many: &Counts<K>,
    ) -> Vec<String> {
        Self::faults(self.first, sizes, few, many, false)
    }

    /// Where the first run and the repeat asked for something else than the line says.
    pub fn broken(
        &self,
        sizes: Sizes,
        few: &[Counts<K>; 2],
        many: &[Counts<K>; 2],
    ) -> Vec<String> {
        let mut faults = self.broken_first(sizes, &few[0], &many[0]);
        let again = Self::faults(self.again, sizes, &few[1], &many[1], true);
        faults.extend(again.into_iter().map(|fault| format!("again: {fault}")));
        faults
    }

    #[track_caller]
    fn passes(&self, faults: &[String]) {
        assert!(faults.is_empty(), "{}: {faults:#?}", self.of);
    }

    fn faults(
        may: &[Grows<K>],
        sizes: Sizes,
        few: &Counts<K>,
        many: &Counts<K>,
        repeat: bool,
    ) -> Vec<String> {
        assert!(
            sizes.few < sizes.many,
            "{sizes:?}: the first is the smaller one"
        );
        let more = (sizes.many - sizes.few) as u64;
        let fault = |what: &K| {
            let (few, many) = (few.of(what), many.of(what));
            let named = may.iter().find(|grows| grows.what == *what);
            if named.is_some() && many == 0 {
                return Some(format!(
                    "{what:?}: none was counted, though the line names it"
                ));
            }
            let each = named.map_or(0, |grows| grows.each);
            let grew = many.saturating_sub(few).div_ceil(more);
            if grew != each {
                let why = named.map_or("no reason", |grows| grows.why);
                return Some(format!(
                    "{what:?} grow by {grew} for each, from {few} to {many}; the line says {each}: {why}"
                ));
            }
            let idle = repeat && named.is_none() && many > 0;
            idle.then(|| format!("{what:?}: {many}, though nothing changed"))
        };
        let named = may.iter().map(|grows| &grows.what);
        let all: BTreeSet<&K> =
            few.counted().chain(many.counted()).chain(named).collect();
        all.into_iter().filter_map(fault).collect()
    }
}
