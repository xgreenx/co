//! Every message's moment and id, by the member who sent it and by each member it was sent to, folded with the log, so
//! an answer about a member's past messages reads memory, not the log.

use std::collections::{
    BTreeSet,
    HashMap,
};

use co_core::At;
use co_store::by_id::ById;
use jiff::Timestamp;

use super::record::{
    MessageId,
    Sent,
};

/// Every message's moment and id, by its sender and by each of its recipients.
#[derive(Debug, Default)]
pub struct Traffic {
    /// The messages each member sent, in the order folded, with when each was logged.
    sent: HashMap<String, Vec<(Timestamp, MessageId)>>,
    /// The messages sent to each member.
    received: HashMap<String, ById<MessageId, ()>>,
    /// When a message first named each member, as its sender or a recipient.
    first: HashMap<String, Timestamp>,
}

impl Traffic {
    /// Folds `sent` in.
    pub fn add(&mut self, sent: &Sent) {
        let at = Timestamp::from(sent.at);
        match self.sent.get_mut(&sent.sender) {
            Some(by) => by.push((at, sent.id)),
            None => {
                self.sent.insert(sent.sender.clone(), vec![(at, sent.id)]);
            }
        }
        self.named(&sent.sender, at);
        for to in &sent.to {
            match self.received.get_mut(to) {
                Some(ids) => ids.put(sent.id, ()),
                None => self
                    .received
                    .entry(to.clone())
                    .or_default()
                    .put(sent.id, ()),
            }
            self.named(to, at);
        }
    }

    /// Notes that `id`, sent to an action, reached `member`.
    pub(crate) fn reached_by(&mut self, member: &str, id: MessageId) {
        let ids = self.received.entry(member.to_owned()).or_default();
        if !ids.holds(id) {
            ids.put(id, ());
        }
    }

    /// The messages `member` sent at `since` or later, in the order logged.
    pub fn sent_since(&self, member: &str, since: At) -> Vec<MessageId> {
        let since = Timestamp::from(since);
        self.sent.get(member).map_or_else(Vec::new, |sent| {
            sent.iter()
                .filter(|(at, _)| *at >= since)
                .map(|(_, id)| *id)
                .collect()
        })
    }

    /// Everybody who sent a message.
    pub fn senders(&self) -> impl Iterator<Item = &str> {
        self.sent.keys().map(String::as_str)
    }

    /// Whether `member` sent any message.
    pub fn wrote(&self, member: &str) -> bool {
        self.sent.contains_key(member)
    }

    /// The messages `member` sent, in the order logged.
    pub fn sent(&self, member: &str) -> impl Iterator<Item = MessageId> {
        self.sent
            .get(member)
            .into_iter()
            .flatten()
            .map(|&(_, id)| id)
    }

    /// The messages sent to `member`, by their ids' order.
    pub fn reached(&self, member: &str) -> BTreeSet<MessageId> {
        self.received
            .get(member)
            .into_iter()
            .flat_map(ById::ids)
            .collect()
    }

    /// Whether `id` is a message sent to `member`.
    pub fn received(&self, member: &str, id: MessageId) -> bool {
        self.received.get(member).is_some_and(|ids| ids.holds(id))
    }

    /// Whether a message named `member`, as its sender or a recipient, at `at` or before.
    pub fn known_by(&self, member: &str, at: At) -> bool {
        self.first
            .get(member)
            .is_some_and(|first| *first <= Timestamp::from(at))
    }

    /// Keeps `at` as `member`'s first moment if no message named it earlier. A member already named costs no
    /// allocation, here or in [`Traffic::add`].
    fn named(&mut self, member: &str, at: Timestamp) {
        match self.first.get_mut(member) {
            Some(first) => *first = (*first).min(at),
            None => {
                self.first.insert(member.to_owned(), at);
            }
        }
    }
}
