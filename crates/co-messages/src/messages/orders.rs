//! The acts on GitHub that managers ordered by a command, as the log holds them: which have no end yet.

use std::collections::BTreeMap;

use crate::messages::record::{
    OrderEnded,
    OrderStarted,
};

/// The orders of the log.
#[derive(Debug, Default)]
pub(crate) struct Orders {
    /// How many were started.
    count: u32,
    /// Those with no end, by their number.
    open: BTreeMap<u32, OrderStarted>,
}

impl Orders {
    pub(crate) fn started(&mut self, start: &OrderStarted) {
        self.count = self.count.max(start.n);
        self.open.insert(start.n, start.clone());
    }

    pub(crate) fn ended(&mut self, ended: &OrderEnded) {
        self.open.remove(&ended.n);
    }

    /// The number of the next one.
    pub(crate) fn next(&self) -> u32 {
        self.count.saturating_add(1)
    }

    /// Those with no end, the oldest first.
    pub(crate) fn open(&self) -> impl Iterator<Item = &OrderStarted> {
        self.open.values()
    }
}
