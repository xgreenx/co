//! The messages of the last days in the order logged, by id.

use std::collections::VecDeque;

use co_core::At;

use super::record::{
    MessageId,
    Sent,
};
use crate::traffic::TrafficRoute;

/// The moment and id of each message logged within [`TrafficRoute::WINDOW`] before the last one.
#[derive(Debug, Default)]
pub(crate) struct Lately(VecDeque<(At, MessageId)>);

impl Lately {
    /// Folds `sent` in, and lets go of those its window no longer reaches.
    pub(crate) fn add(&mut self, sent: &Sent) {
        self.0.push_back((sent.at, sent.id));
        let since = sent.at - TrafficRoute::WINDOW;
        while self.0.front().is_some_and(|(at, _)| *at < since) {
            self.0.pop_front();
        }
    }

    /// Those at `since` or later, in the order logged.
    pub(crate) fn since(&self, since: At) -> Vec<MessageId> {
        let kept = self.0.iter().filter(|(at, _)| *at >= since);
        kept.map(|(_, id)| *id).collect()
    }
}
