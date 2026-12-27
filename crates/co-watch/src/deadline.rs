//! When each timed read or tell the watcher keeps falls due: one deadline per key, the earliest first.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    time::Instant,
};

/// Each pending deadline by its key. Setting a key again moves its deadline; a due one fires once.
#[derive(Debug)]
pub struct Deadlines<K> {
    at: BTreeMap<K, Instant>,
    order: BTreeSet<(Instant, K)>,
}

impl<K: Ord + Clone> Deadlines<K> {
    /// No deadline.
    pub fn new() -> Deadlines<K> {
        Deadlines {
            at: BTreeMap::new(),
            order: BTreeSet::new(),
        }
    }

    /// `key` falls due at `at`, in place of any earlier deadline it had.
    pub fn set(&mut self, key: K, at: Instant) {
        self.cancel(&key);
        self.order.insert((at, key.clone()));
        self.at.insert(key, at);
    }

    /// `key` no longer falls due.
    pub fn cancel(&mut self, key: &K) {
        if let Some(at) = self.at.remove(key) {
            self.order.remove(&(at, key.clone()));
        }
    }

    /// The earliest deadline; none when no key waits.
    pub fn next(&self) -> Option<Instant> {
        self.order.first().map(|(at, _)| *at)
    }

    /// The keys due at `now`, earliest first, each dropped as it fires.
    pub fn due(&mut self, now: Instant) -> Vec<K> {
        let mut due = Vec::new();
        while let Some((at, key)) = self.order.pop_first() {
            if at > now {
                self.order.insert((at, key));
                break;
            }
            self.at.remove(&key);
            due.push(key);
        }
        due
    }
}

impl<K: Ord + Clone> Default for Deadlines<K> {
    fn default() -> Deadlines<K> {
        Deadlines::new()
    }
}
