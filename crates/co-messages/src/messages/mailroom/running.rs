//! The mail of actions: who works on which, what waits at each, and who reads it there.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    mem,
};

use co_core::TaskId;
use co_store::{
    action::{
        Act,
        Action,
    },
    order::Subtask,
    raised::TaskQuestions,
};

use super::Mailroom;
use crate::{
    messages::{
        inbox::Inbox,
        left_open::Owed,
        record::{
            MessageId,
            Sent,
        },
    },
    msg::{
        acted::Named,
        decisions::LogEnd,
    },
};

/// Who works on which action, and which reviews wait for a reader.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Runners {
    /// Each action that somebody works on, by its place.
    places: BTreeMap<String, Runs>,
    /// The places of the reviews whose seat is open to its role.
    open: BTreeSet<String>,
}

/// An action, and whose chats run it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Runs {
    action: Action,
    members: BTreeSet<String>,
}

impl Runners {
    /// Notes that the chat of `member` runs `action`. Two members of one role can each have a seat of one change.
    pub fn runs(&mut self, action: Action, member: impl Into<String>) {
        let place = self.places.entry(action.place());
        let members = BTreeSet::new();
        let one = place.or_insert(Runs { action, members });
        one.members.insert(member.into());
    }

    /// Notes that a member of its role can take the review `action`.
    pub fn opens(&mut self, action: &Action) {
        self.open.insert(action.place());
    }

    /// Each action with a member whose chat runs it.
    pub fn all(&self) -> impl Iterator<Item = (&Action, &str)> {
        self.places.values().flat_map(|one| {
            let members = one.members.iter();
            members.map(|member| (&one.action, member.as_str()))
        })
    }

    /// Those whose chats run what lies at `place`.
    fn at(&self, place: &str) -> impl Iterator<Item = &str> {
        let members = self.places.get(place).map(|one| &one.members);
        members.into_iter().flatten().map(String::as_str)
    }

    /// The places of what the chat of `member` runs.
    pub(crate) fn places_of(&self, member: &str) -> impl Iterator<Item = &str> {
        let own = self.places.iter();
        let own = own.filter(move |(_, one)| one.members.contains(member));
        own.map(|(place, _)| place.as_str())
    }
}

impl Mailroom {
    /// Takes `runners` from now on; whether mail that is unread or open changed hands with it, or all of them are known for
    /// the first time. `staff` is how far the staff log was read for it; none while the seats of the reviews are not known
    /// yet.
    pub(crate) fn run(&mut self, runners: Runners, staff: Option<LogEnd>) -> bool {
        let first = self.staff.is_none() && staff.is_some();
        self.staff = staff;
        let before = mem::replace(&mut self.runners, runners);
        let mut inboxes = self.index.inboxes.iter();
        let moved = inboxes.any(|(address, inbox)| {
            Action::is_named(address)
                && !inbox.is_empty()
                && !before.at(address).eq(self.runners.at(address))
        });
        let moved = first || moved;
        self.turns += u64::from(moved);
        moved
    }

    /// The staff log as far as it is known here who runs what; none while nobody told it yet.
    pub(crate) fn runs_as_of(&self) -> Option<&LogEnd> {
        self.staff.as_ref()
    }

    /// The asks at `action` that somebody read there and nobody answered, the oldest first: whoever takes it in a
    /// conversation that does not hold them reads them so.
    pub fn owed_at(&self, action: &Action) -> Vec<Owed> {
        let inbox = self.index.inboxes.get(&action.place());
        let open = inbox.into_iter().flat_map(Inbox::open);
        open.filter(|ask| ask.read.is_some())
            .map(|ask| Owed::from(&ask.sent))
            .collect()
    }

    /// The members whose chats run `action`; none while nobody works on it.
    pub fn runners(&self, action: &Action) -> Vec<&str> {
        self.runners.at(&action.place()).collect()
    }

    /// Whether the chat of `member` runs `action`.
    pub fn is_run_by(&self, action: &Action, member: &str) -> bool {
        self.runners.at(&action.place()).any(|one| one == member)
    }

    /// Whether somebody reads what waits at `action`, or will once they take it: the work on a row goes on until its end,
    /// and a review while it has a reader or an open seat. All do while it is not known yet who works on what.
    pub fn goes_on(&self, action: &Action) -> bool {
        let place = action.place();
        matches!(action.act, Act::Work(_))
            || self.staff.is_none()
            || self.runners.open.contains(&place)
            || self.runners.at(&place).next().is_some()
    }

    /// The action that `member` asks from: the one its chat runs of the row `about`, else the only one whose row or change
    /// `text` names. None where the message names none: it may be about anything.
    pub(crate) fn asks_from(
        &self,
        member: &str,
        about: Option<&Subtask>,
        text: &str,
    ) -> Option<Action> {
        let named = match about {
            Some(row) => BTreeSet::from([Named::Row(row.clone())]),
            None => Named::in_text(text),
        };
        let is_named = |action: &&Action| match &action.act {
            Act::Work(row) => named.contains(&Named::Row(row.clone())),
            Act::Review { change, .. } => named.contains(&Named::Request(change.clone())),
            _ => false,
        };
        let own = self.runners.all().filter(|(_, one)| *one == member);
        let mut own = own.map(|(action, _)| action).filter(is_named);
        let only = own.next()?;
        own.next().is_none().then(|| only.clone())
    }

    /// How a message to whoever has `asks`, which lie at `address`, is addressed: by the member, or by the action's key, as
    /// the asks were.
    pub(crate) fn written_to(&self, address: &str, asks: &[MessageId]) -> String {
        let asked = || {
            let inbox = self.index.inboxes.get(address)?;
            inbox.ask(*asks.first()?)?.action()
        };
        asked().map_or_else(|| address.to_owned(), |action| action.to_string())
    }

    /// Who reads what `address` gets: the member itself, or those whose chats run the action; nobody for an action that
    /// nobody works on.
    pub(crate) fn readers<'a>(
        &'a self,
        address: &'a str,
    ) -> impl Iterator<Item = &'a str> {
        let member = (!Action::is_named(address)).then_some(address);
        member.into_iter().chain(self.runners.at(address))
    }

    /// What waits in `inbox`, one of an action, for whoever works on it next: its open asks, and each unread message that
    /// asks nothing and prompts or answers.
    fn waiting<'a>(&'a self, inbox: &'a Inbox) -> impl Iterator<Item = &'a Sent> {
        let told = inbox.unread().filter(|sent| {
            (sent.prompts() || sent.answer) && !self.index.asked.contains(&sent.id)
        });
        inbox.open().map(|ask| &ask.sent).chain(told)
    }

    /// The open asks and the unread messages that prompt at an action nobody works on, with that action, by the time they
    /// were sent. None while it is not known yet who works on what.
    pub fn unrun(&self) -> Vec<(Action, &Sent)> {
        if self.staff.is_none() {
            return Vec::new();
        }
        let inboxes = self.index.inboxes.iter();
        let mut waiting: Vec<(Action, &Sent)> = inboxes
            .filter(|(address, _)| self.readers(address).next().is_none())
            .flat_map(|(_, inbox)| self.waiting(inbox))
            .filter_map(|sent| Some((sent.action()?, sent)))
            .collect();
        waiting.sort_by_key(|(_, sent)| sent.at);
        waiting
    }

    /// Each action that an open ask or an unread message that prompts waits at, whoever works on it.
    pub fn waited_at(&self) -> BTreeSet<Action> {
        let inboxes = self.index.inboxes.iter();
        let inboxes = inboxes.filter(|(address, _)| Action::is_named(address));
        let waiting = inboxes.flat_map(|(_, inbox)| self.waiting(inbox));
        waiting.filter_map(Sent::action).collect()
    }

    /// The questions of `tasks`, and each row that a message waits at.
    pub fn told_of(&self, tasks: &[TaskId]) -> TaskQuestions {
        let rows = self.waited_at().into_iter();
        let rows = rows.filter_map(|action| match action.act {
            Act::Work(row) => Some(row),
            _ => None,
        });
        self.questions().of(tasks).with_asks_at(rows)
    }

    /// The action that the message `id` lies at; none for one to members.
    pub(crate) fn lies_at(&self, id: MessageId) -> Option<&str> {
        self.index.mailed.get(&id).map(String::as_str)
    }

    /// Whether the message `id` is `member`'s to end: sent to it, or to an action that its chat runs now.
    pub(crate) fn has(&self, member: &str, id: MessageId) -> bool {
        match self.lies_at(id) {
            Some(place) => self.runners.at(place).any(|one| one == member),
            None => self.index.traffic.received(member, id),
        }
    }

    /// Whether the message `id` reached `member`: sent to it, or to an action that it runs or read the message at.
    pub fn reached(&self, member: &str, id: MessageId) -> bool {
        self.index.traffic.received(member, id) || self.has(member, id)
    }

    /// Whether somebody still owes the ask `id` an answer.
    pub(crate) fn is_open(&self, id: MessageId) -> bool {
        let mut inboxes = self.index.inboxes.values();
        inboxes.any(|inbox| inbox.ask(id).is_some())
    }
}
