//! One member's part of the messages log: its unread messages, its queue of asks and its last message's place.

use std::collections::{
    BTreeMap,
    BTreeSet,
    VecDeque,
};

use co_core::{
    At,
    PullRequestRef,
    WATCHER,
};

use super::record::{
    MessageId,
    Sent,
    Until,
};
use crate::envelope::Prompting;

/// How many of the messages a member read last are kept with when.
const LAST_READ: usize = 32;

/// What the messages log holds for one member, as far as its commands ask.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Inbox {
    /// The messages to the member it has not read, by their place in the log: in the order logged.
    unread: BTreeMap<u64, Sent>,
    /// Each unread message's id and place: a read finds the messages it clears without a walk of `unread`.
    places: BTreeSet<(MessageId, u64)>,
    /// Its asks not resolved yet, in the order logged.
    asks: Vec<Ask>,
    /// The place in the log of the last message that reached the member: the first message folded is 1.
    place: Option<u64>,
    /// Read marks logged ahead of the message they name, which a log merged out of order holds.
    ahead: Ahead,
    /// The messages it read last and when, at most [`LAST_READ`], in the order logged.
    last: VecDeque<(MessageId, At)>,
}

/// An ask of the member's: a message that waits in its queue until the member answers it, hands it on or parks it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Ask {
    pub(crate) sent: Sent,
    /// When the member first read it.
    pub(crate) read: Option<At>,
    /// The event a park waits for, until it comes.
    parked: Option<Until>,
    /// When what it was parked for last came.
    came: Option<At>,
    /// Whether the member ever parked it.
    kept: bool,
}

impl Ask {
    /// Whether it stands in the queue: never parked, or its park's event came.
    pub(crate) fn queued(&self) -> bool {
        self.parked.is_none()
    }

    /// Since when it is in the member's hands: its first read, or the end of its park where that came later. None while it
    /// is unread or parked.
    pub(crate) fn in_hands(&self) -> Option<At> {
        let read = self.read.filter(|_| self.queued())?;
        Some(self.came.map_or(read, |came| came.max(read)))
    }
}

/// What names a message the member has not got yet: the highest id it got, and the read marks past it, each with its moment.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Ahead {
    got: Option<MessageId>,
    read: BTreeMap<MessageId, At>,
}

impl Inbox {
    /// A message reaching the member, the `place`-th message in the log.
    pub(crate) fn got(&mut self, sent: &Sent, place: u64) {
        self.place = Some(place);
        self.ahead.got = self.ahead.got.max(Some(sent.id));
        if !self.ahead.read.contains_key(&sent.id) {
            self.unread.insert(place, sent.clone());
            self.places.insert((sent.id, place));
        }
    }

    /// A message that asks the member, which reached it already: it waits in the queue until resolved.
    pub(crate) fn add_ask(&mut self, sent: &Sent) {
        self.asks.push(Ask {
            sent: sent.clone(),
            read: self.ahead.read.get(&sent.id).copied(),
            parked: None,
            came: None,
            kept: false,
        });
    }

    /// The member's read mark at `at` of a message: each unread one with its id leaves, found through `places`, and its
    /// open ask keeps the first mark's moment.
    pub(crate) fn read(&mut self, id: MessageId, at: At) {
        if self.ahead.got.is_none_or(|got| id > got) {
            self.ahead.read.entry(id).or_insert(at);
        }
        if let Some(ask) = self.asks.iter_mut().find(|a| a.sent.id == id) {
            ask.read.get_or_insert(at);
        }
        if self.waits(id) {
            if self.last.len() == LAST_READ {
                self.last.pop_front();
            }
            self.last.push_back((id, at));
        }
        self.delivered(id);
    }

    /// Whether the member has a message `id` it has not read.
    pub fn waits(&self, id: MessageId) -> bool {
        self.unread_place(id).is_some()
    }

    /// When the member first read its open ask `id`; none for one it has not read, answered, handed on or took.
    pub fn read_at(&self, id: MessageId) -> Option<At> {
        self.asks.iter().find(|ask| ask.sent.id == id)?.read
    }

    /// The messages the member read at `at` or later, of the last ones it read.
    pub fn read_since(&self, at: At) -> Vec<MessageId> {
        let since = self.last.iter().filter(|(_, read)| *read >= at);
        since.map(|(id, _)| *id).collect()
    }

    /// The place in the log of the first unread message with id `id`.
    fn unread_place(&self, id: MessageId) -> Option<u64> {
        self.places
            .range((id, u64::MIN)..=(id, u64::MAX))
            .next()
            .map(|&(_, place)| place)
    }

    /// The member's answer to its ask `id`, or its hand of it to another member: the ask leaves the queue.
    pub(crate) fn resolved(&mut self, id: MessageId) {
        self.asks.retain(|a| a.sent.id != id);
    }

    /// The message `id` is unread no more.
    fn delivered(&mut self, id: MessageId) {
        while let Some(place) = self.unread_place(id) {
            self.places.remove(&(id, place));
            self.unread.remove(&place);
        }
    }

    /// The sender took its ask `id` back: the member neither owes an answer nor reads it any more.
    pub(crate) fn withdrawn(&mut self, id: MessageId) {
        self.resolved(id);
        self.delivered(id);
    }

    /// The member's park of its ask `id` until `until`.
    pub(crate) fn park(&mut self, id: MessageId, until: &Until) {
        if let Some(ask) = self.asks.iter_mut().find(|a| a.sent.id == id) {
            ask.parked = match until {
                Until::Past(_) => None,
                Until::Answer(_) | Until::Settled(_) | Until::Need(_) => {
                    Some(until.clone())
                }
            };
            ask.kept = true;
        }
    }

    /// Whether the member ever parked its open ask `id`: it said when it comes back to it.
    pub fn kept(&self, id: MessageId) -> bool {
        self.asks.iter().any(|a| a.sent.id == id && a.kept)
    }

    /// What its open ask `id` is parked for; none for one that stands in the queue.
    pub fn parked(&self, id: MessageId) -> Option<&Until> {
        let ask = self.asks.iter().find(|ask| ask.sent.id == id)?;
        ask.parked.as_ref()
    }

    /// Whether an ask of the member's not resolved yet, parked or not, links `pr`.
    pub fn asked_about(&self, pr: &PullRequestRef) -> bool {
        self.asks
            .iter()
            .any(|a| PullRequestRef::linked(&a.sent.text).any(|linked| linked == *pr))
    }

    /// The first open ask of the watcher's that says one of `texts`.
    pub fn told(&self, texts: &[&str]) -> Option<&Sent> {
        let mut asks = self.asks.iter().map(|ask| &ask.sent);
        asks.find(|sent| sent.sender == WATCHER && texts.contains(&sent.text.as_str()))
    }

    /// Parks each ask parked until `event` until `instead`.
    pub(crate) fn reparked(&mut self, event: &Until, instead: &Until) {
        self.asks
            .iter_mut()
            .filter(|a| a.parked.as_ref() == Some(event))
            .for_each(|a| a.parked = Some(instead.clone()));
    }

    /// Its asks parked until `event`, in the order logged.
    pub(crate) fn until<'i>(
        &'i self,
        event: &'i Until,
    ) -> impl Iterator<Item = MessageId> + 'i {
        let parked = self
            .asks
            .iter()
            .filter(|a| a.parked.as_ref() == Some(event));
        parked.map(|a| a.sent.id)
    }

    /// Returns each ask parked until `event` to the queue: the event came at `at`.
    pub(crate) fn returned(&mut self, event: &Until, at: At) {
        for ask in self
            .asks
            .iter_mut()
            .filter(|a| a.parked.as_ref() == Some(event))
        {
            ask.parked = None;
            ask.came = Some(at);
        }
    }

    /// The messages to the member it has not read, in the order logged.
    pub fn unread(&self) -> impl Iterator<Item = &Sent> {
        self.unread.values()
    }

    /// Its unread messages that prompt it now, in the order logged.
    pub fn prompting(&self) -> impl Iterator<Item = Prompting> + '_ {
        self.unread()
            .filter(|sent| sent.prompts())
            .map(|sent| Prompting {
                id: sent.id,
                summons: sent.summons(),
            })
    }

    /// Its unread notices that a member or a person sent, in the order logged: they prompt nobody and ride with its next
    /// prompt, as the watcher's own do.
    pub fn notices(&self) -> impl Iterator<Item = &Sent> {
        self.unread()
            .filter(|sent| !sent.prompts() && sent.sender != WATCHER)
    }

    /// The member's queue: its asks it has not answered, handed on or parked, and each parked one
    /// whose event came, in the order logged.
    pub fn queue(&self) -> impl Iterator<Item = &Sent> {
        self.asks.iter().filter(|a| a.queued()).map(|a| &a.sent)
    }

    /// Its asks not resolved yet, parked or not, in the order logged.
    pub(crate) fn open(&self) -> impl Iterator<Item = &Ask> {
        self.asks.iter()
    }

    /// The member's ask `id` it has not resolved, parked or not: the one an answer, a hand or a park of it names.
    pub fn ask(&self, id: MessageId) -> Option<&Sent> {
        self.asks.iter().map(|a| &a.sent).find(|m| m.id == id)
    }

    /// The place in the log of the last message that reached the member.
    pub(crate) fn place(&self) -> Option<u64> {
        self.place
    }

    /// The member's load for a dispatch: its unread messages that prompt and the asks in its queue it read;
    /// a notice that rides is no work until the member's next wake.
    pub fn load(&self) -> usize {
        let read = |a: &&Ask| self.unread_place(a.sent.id).is_none();
        self.unread().filter(|m| m.prompts()).count()
            + self.asks.iter().filter(read).filter(|a| a.queued()).count()
    }
}
