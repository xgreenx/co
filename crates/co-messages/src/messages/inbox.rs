//! What the messages log holds for one address, a member or an action: its unread messages, its queue of asks and its
//! last message's place; and a member's mail, which is its own and that of the actions its chat runs.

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

/// What the messages log holds for one address, as far as the commands of whoever reads there ask.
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
    /// Its place in the log.
    place: u64,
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
    pub(crate) fn add_ask(&mut self, sent: &Sent, place: u64) {
        self.asks.push(Ask {
            sent: sent.clone(),
            place,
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
    fn waits(&self, id: MessageId) -> bool {
        self.unread_place(id).is_some()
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

    /// Parks each ask parked until `event` until `instead`.
    pub(crate) fn reparked(&mut self, event: &Until, instead: &Until) {
        self.asks
            .iter_mut()
            .filter(|a| a.parked.as_ref() == Some(event))
            .for_each(|a| a.parked = Some(instead.clone()));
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

    /// Whether nothing in it is unread or open.
    pub(crate) fn is_empty(&self) -> bool {
        self.unread.is_empty() && self.asks.is_empty()
    }

    /// Its ask `id` not resolved yet, parked or not.
    pub(crate) fn ask(&self, id: MessageId) -> Option<&Sent> {
        self.asks
            .iter()
            .map(|ask| &ask.sent)
            .find(|sent| sent.id == id)
    }

    /// Its messages that nobody read, in the order logged.
    pub(crate) fn unread(&self) -> impl Iterator<Item = &Sent> {
        self.unread.values()
    }

    /// Its asks not resolved yet, parked or not, in the order logged.
    pub(crate) fn open(&self) -> impl Iterator<Item = &Ask> {
        self.asks.iter()
    }
}

/// A member's mail as it stands now: what the log holds for the member, and for each action that its chat runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mail<'r>(pub(crate) Vec<&'r Inbox>);

impl<'r> Mail<'r> {
    /// Whether the member has a message `id` it has not read.
    pub fn waits(&self, id: MessageId) -> bool {
        self.0.iter().any(|inbox| inbox.waits(id))
    }

    /// When its open ask `id` was first read; none for one that is unread, answered, handed on or taken.
    pub fn read_at(&self, id: MessageId) -> Option<At> {
        self.of_id(id)?.read
    }

    /// The messages the member read at `at` or later, of the last ones it read.
    pub fn read_since(&self, at: At) -> Vec<MessageId> {
        let last = self.0.iter().flat_map(|inbox| &inbox.last);
        let mut read: Vec<(At, MessageId)> = last
            .filter(|(_, read)| *read >= at)
            .map(|(id, read)| (*read, *id))
            .collect();
        read.sort_by_key(|(read, _)| *read);
        read.into_iter().map(|(_, id)| id).collect()
    }

    /// Whether the member ever parked its open ask `id`: it said when it comes back to it.
    pub fn kept(&self, id: MessageId) -> bool {
        self.of_id(id).is_some_and(|ask| ask.kept)
    }

    /// What its open ask `id` is parked for; none for one that stands in the queue.
    pub fn parked(&self, id: MessageId) -> Option<&'r Until> {
        self.of_id(id)?.parked.as_ref()
    }

    /// Whether an ask of the member's not resolved yet, parked or not, links `pr`.
    pub fn asked_about(&self, pr: &PullRequestRef) -> bool {
        self.open()
            .any(|a| PullRequestRef::linked(&a.sent.text).any(|linked| linked == *pr))
    }

    /// The first open ask of the watcher's that says one of `texts`.
    pub fn told(&self, texts: &[&str]) -> Option<&'r Sent> {
        let mut asks = self.open().map(|ask| &ask.sent);
        asks.find(|sent| sent.sender == WATCHER && texts.contains(&sent.text.as_str()))
    }

    /// Its asks parked until `event`, in the order logged.
    pub(crate) fn until(&self, event: &Until) -> Vec<MessageId> {
        let parked = self.open().filter(|a| a.parked.as_ref() == Some(event));
        parked.map(|a| a.sent.id).collect()
    }

    /// The messages to the member it has not read, in the order logged.
    pub fn unread(&self) -> impl Iterator<Item = &'r Sent> + use<'r> {
        let mut unread: Vec<(u64, &'r Sent)> = Vec::new();
        for inbox in &self.0 {
            unread.extend(inbox.unread.iter().map(|(place, sent)| (*place, sent)));
        }
        unread.sort_by_key(|(place, _)| *place);
        unread.into_iter().map(|(_, sent)| sent)
    }

    /// Its unread messages that prompt it now, in the order logged.
    pub fn prompting(&self) -> impl Iterator<Item = Prompting> + use<'r> {
        self.unread()
            .filter(|sent| sent.prompts())
            .map(|sent| Prompting {
                id: sent.id,
                summons: sent.summons(),
            })
    }

    /// Its unread notices that a member or a person sent, in the order logged: they prompt nobody and ride with its next
    /// prompt, as the watcher's own do.
    pub fn notices(&self) -> impl Iterator<Item = &'r Sent> + use<'r> {
        self.unread()
            .filter(|sent| !sent.prompts() && sent.sender != WATCHER)
    }

    /// The member's queue: its asks it has not answered, handed on or parked, and each parked one
    /// whose event came, in the order logged.
    pub fn queue(&self) -> impl Iterator<Item = &'r Sent> + use<'r> {
        self.open().filter(|a| a.queued()).map(|a| &a.sent)
    }

    /// Its asks not resolved yet, parked or not, in the order logged.
    pub(crate) fn open(&self) -> impl Iterator<Item = &'r Ask> + use<'r> {
        let mut asks: Vec<&'r Ask> = Vec::new();
        for inbox in &self.0 {
            asks.extend(&inbox.asks);
        }
        if self.0.len() > 1 {
            asks.sort_by_key(|ask| ask.place);
        }
        asks.into_iter()
    }

    /// The member's ask `id` it has not resolved, parked or not: the one an answer, a hand or a park of it names.
    pub fn ask(&self, id: MessageId) -> Option<&'r Sent> {
        self.of_id(id).map(|ask| &ask.sent)
    }

    fn of_id(&self, id: MessageId) -> Option<&'r Ask> {
        let mut asks = self.0.iter().flat_map(|inbox| &inbox.asks);
        asks.find(|ask| ask.sent.id == id)
    }

    /// The place in the log of the last message that reached the member.
    pub(crate) fn place(&self) -> Option<u64> {
        self.0.iter().filter_map(|inbox| inbox.place).max()
    }

    /// The member's load for a dispatch: its unread messages that prompt and the asks in its queue it read;
    /// a notice that rides is no work until the member's next wake.
    pub fn load(&self) -> usize {
        let read = |a: &&Ask| !self.waits(a.sent.id);
        self.unread().filter(|m| m.prompts()).count()
            + self.open().filter(read).filter(|a| a.queued()).count()
    }
}
