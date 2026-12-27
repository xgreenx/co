//! What a run asked for.

use std::{
    collections::BTreeMap,
    mem,
    sync::{
        Arc,
        Mutex,
        MutexGuard,
        PoisonError,
    },
};

/// How often each thing was asked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Counts<K>(BTreeMap<K, u64>);

impl<K> Default for Counts<K> {
    fn default() -> Counts<K> {
        Counts(BTreeMap::new())
    }
}

impl<K: Ord> Counts<K> {
    /// How often `what` was asked for.
    pub fn of(&self, what: &K) -> u64 {
        self.0.get(what).copied().unwrap_or_default()
    }

    /// Each thing that was counted.
    pub(crate) fn counted(&self) -> impl Iterator<Item = &K> {
        self.0.keys()
    }

    fn add(&mut self, what: K, more: u64) {
        *self.0.entry(what).or_default() += more;
    }
}

impl<K: Ord> FromIterator<(K, u64)> for Counts<K> {
    /// The sum for each thing.
    fn from_iter<T: IntoIterator<Item = (K, u64)>>(counted: T) -> Counts<K> {
        let mut counts = Counts::default();
        for (what, more) in counted {
            counts.add(what, more);
        }
        counts
    }
}

/// A count that the parts of a program share with the test that runs them. Each clone adds to the same one, from any
/// thread.
#[derive(Debug)]
pub struct Counter<K>(Arc<Mutex<Counts<K>>>);

impl<K> Clone for Counter<K> {
    fn clone(&self) -> Counter<K> {
        Counter(Arc::clone(&self.0))
    }
}

impl<K> Default for Counter<K> {
    fn default() -> Counter<K> {
        Counter(Arc::default())
    }
}

impl<K: Ord> Counter<K> {
    /// Counts `more` of `what`.
    pub fn add(&self, what: K, more: u64) {
        self.counts().add(what, more);
    }

    /// What was counted since the last take.
    pub fn take(&self) -> Counts<K> {
        mem::take(&mut *self.counts())
    }

    /// A panic of another holder leaves whole counts behind.
    #[expect(
        clippy::disallowed_methods,
        reason = "`co_core::Whole` says it, and this crate uses none of the others"
    )]
    fn counts(&self) -> MutexGuard<'_, Counts<K>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
