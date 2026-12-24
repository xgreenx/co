//! `msg.inbox`, `msg.show`, `msg.read`, `msg.unread`, `queue.open` and `queue.merge_lines`: what a member reads of
//! its mail, the answers its queue holds it to and the merges it is asked for. The staff and the answers owed are read, and each message is shaped, with the
//! mailroom's lock let go; under it run only the fold's reads and the read marks' append.

use std::sync::Arc;

use co_core::{At, Clock, MemberName, PullRequestRef, Refusal};

use crate::answer::{Answer, Asking};
use crate::envelope::{
    EndedRoute, InboxAsk, InboxRoute, MessageId, ReadRoute, Received, ShowRoute, Unread, UnreadRoute,
};
use crate::members::{Reach, Staff};
use crate::messages::record::{MergeLine, Sent};
use crate::messages::room::Room;
use crate::msg::delivered::{Deliveries, Seen};
use crate::queue::{Item, LastMergeLinesRoute, MergeLinesRoute, OpenRoute, Owing};

/// The answers that read a member's mail, over the daemon's mailroom.
#[derive(Clone)]
pub struct Reading {
    /// The daemon's mailroom.
    pub room: Arc<Room>,
    /// Who the members are, for each recipient's label and each name's members.
    pub staff: Arc<dyn Staff>,
    /// Which closed tasks each member owes its answer on what it learned.
    pub owing: Arc<dyn Owing>,
    /// What each calling session was delivered and may have read since.
    pub deliveries: Arc<Deliveries>,
    /// The daemon's clock.
    pub clock: Arc<dyn Clock + Send + Sync>,
}

impl Reading {
    /// Who a message can reach now: the staff, read before any lock.
    fn reach(&self) -> Result<Reach, Refusal> {
        self.staff.reach()
    }

    pub(crate) fn now(&self) -> At {
        self.clock.now().into()
    }

    /// `messages` as their recipients receive them, each recipient labelled as `reach` names it.
    pub(crate) fn received(reach: &Reach, messages: &[Sent]) -> Result<Vec<Received>, Refusal> {
        messages
            .iter()
            .map(|sent| {
                Received::of(sent, |member| reach.directory.label(member).to_owned())
                    .map_err(|e| Refusal::new(format!("message {} cannot be shown: {e}", sent.id)))
            })
            .collect()
    }
}

impl Answer<InboxRoute> for Reading {
    /// The caller's unread messages, oldest first, from the fold; with `all`, every message to or from it, read from
    /// the log's files once the lock is let go; with `after`, only those numbered above it. What its conversation read
    /// since it was delivered is read first.
    fn answer(&self, asking: &Asking, ask: InboxAsk) -> Result<Vec<Received>, Refusal> {
        self.deliveries.settle(asking, Seen::In(None), &self.room, self.now());
        let reach = self.reach()?;
        let member = asking.member.as_str();
        let mut messages = if ask.all {
            let written = self.room.read(|mailroom| mailroom.written());
            written
                .messages(member)
                .map_err(|e| Refusal::new(format!("the daemon's log cannot be read: {e}")))?
        } else {
            self.room
                .read(|mailroom| mailroom.inbox(member).unread().cloned().collect::<Vec<Sent>>())
        };
        if let Some(after) = ask.after {
            messages.retain(|sent| sent.id > after);
        }
        Self::received(&reach, &messages)
    }
}

impl Answer<ShowRoute> for Reading {
    /// The message `id` when the caller sent or received it; another member's message refuses as a missing one does,
    /// so an id tells the caller nothing of mail not its own.
    fn answer(&self, asking: &Asking, id: MessageId) -> Result<Received, Refusal> {
        let reach = self.reach()?;
        let member = asking.member.as_str();
        let found = self
            .room
            .read(|mailroom| mailroom.line(id))
            .map(|line| line.message())
            .transpose()
            .map_err(|e| Refusal::new(format!("the daemon's log cannot be read: {e}")))?
            .filter(|sent| sent.opens_to(member))
            .ok_or_else(|| Refusal::new(format!("no message {id} of yours")))?;
        Received::of(&found, |to| reach.directory.label(to).to_owned())
            .map_err(|e| Refusal::new(format!("message {id} cannot be shown: {e}")))
    }
}

impl Answer<ReadRoute> for Reading {
    /// Marks read each of the caller's unread messages `ids` names, in one append, and answers those it marked.
    fn answer(&self, asking: &Asking, ids: Vec<MessageId>) -> Result<Vec<MessageId>, Refusal> {
        let at = self.now();
        self.room
            .mark_read(asking.member.as_str(), &ids, at)
            .map_err(|e| Refusal::new(format!("the read marks did not log: {e}")))
    }
}

impl Answer<EndedRoute> for Reading {
    /// Counts the caller's normal turn end as its plan answering ([`Room::serve`]), and as the model's answer to every
    /// message the turn took.
    fn answer(&self, asking: &Asking, (): ()) -> Result<(), Refusal> {
        self.room.serve();
        self.deliveries.settle(asking, Seen::Ended, &self.room, self.now());
        Ok(())
    }
}

impl Answer<MergeLinesRoute> for Reading {
    /// The lines in the order asked, for any caller: a line names a pull request and a head, never its author's words.
    fn answer(&self, _asking: &Asking, ids: Vec<MessageId>) -> Result<Vec<MergeLine>, Refusal> {
        Ok(self.room.read(|mailroom| {
            ids.into_iter()
                .filter_map(|id| mailroom.merge_line(id))
                .cloned()
                .collect()
        }))
    }
}

impl Answer<LastMergeLinesRoute> for Reading {
    /// For any caller, as [`MergeLinesRoute`] is.
    fn answer(&self, _asking: &Asking, pr: PullRequestRef) -> Result<Vec<MergeLine>, Refusal> {
        Ok(self
            .room
            .read(|mailroom| mailroom.last_merge_lines(&pr).cloned().collect()))
    }
}

impl Answer<OpenRoute> for Reading {
    /// The caller's open items, each message once: those to it that it has not read, oldest first, a delivery its
    /// conversation holds by now being read; then, while the ask gate stands, each ask logged after the gate
    /// that it read and has not answered, handed on or parked, or whose park's event came; then each closed
    /// task whose close left it owing its answer on what it learned, which `co memory learned` clears.
    fn answer(&self, asking: &Asking, (): ()) -> Result<Vec<Item>, Refusal> {
        let now = self.now();
        let looked = self.deliveries.settle(asking, Seen::In(None), &self.room, now);
        let (unread, asks) = self.room.read(|mailroom| {
            let inbox = mailroom.inbox(asking.member.as_str());
            let unread: Vec<Sent> = inbox.unread().cloned().collect();
            let asks: Vec<Item> = inbox
                .queue(now)
                .filter(|ask| mailroom.gates(ask.id) && !unread.iter().any(|sent| sent.id == ask.id))
                .filter_map(|ask| {
                    Some(Item::Ask {
                        id: ask.id,
                        from: ask.member()?,
                        at: ask.at,
                        review: mailroom.review_ask(ask),
                    })
                })
                .collect();
            (unread, asks)
        });
        let unread = unread.iter().filter_map(|sent| {
            Some(Item::Unread {
                id: sent.id,
                from: sent.member()?,
                at: sent.at,
                wake: sent.wakes(),
                quiet: sent.quiet(),
                landed: looked.transcript.clone().filter(|_| looked.landed.contains(&sent.id)),
            })
        });
        let learned = self.owing.learned(asking.member.as_str())?;
        let learned = learned.into_iter().map(|task| Item::Learned { task });
        Ok(unread.chain(asks).chain(learned).collect())
    }
}

impl Answer<UnreadRoute> for Reading {
    /// Each name's unread count: the unread messages of every member the name resolves to. A name that names no
    /// member refuses the ask.
    fn answer(&self, _: &Asking, names: Vec<MemberName>) -> Result<Vec<Unread>, Refusal> {
        let reach = self.reach()?;
        let members: Vec<(MemberName, Vec<String>)> = names
            .into_iter()
            .map(|name| reach.directory.resolve(name.as_str()).map(|members| (name, members)))
            .collect::<Result<_, _>>()?;
        Ok(self.room.read(|mailroom| {
            members
                .into_iter()
                .map(|(name, members)| {
                    let count: usize = members
                        .iter()
                        .map(|member| mailroom.inbox(member).unread().count())
                        .sum();
                    Unread {
                        name,
                        count: u32::try_from(count).unwrap_or(u32::MAX),
                    }
                })
                .collect()
        }))
    }
}
