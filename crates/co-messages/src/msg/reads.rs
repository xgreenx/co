//! `msg.inbox`, `msg.find`, `msg.show`, `msg.read`, `queue.open` and `queue.merge_lines`: what a member reads of its
//! mail, the answers its queue holds it to and the merges it is asked for. The staff and the answers owed are read, and
//! each message is shaped, with the mailroom's lock let go; under it run only the fold's reads and the read marks'
//! append.

use std::{
    collections::VecDeque,
    fmt::Display,
    sync::Arc,
};

use co_core::{
    At,
    Clock,
    Fold as _,
    MemberName,
    PullRequestRef,
    Refusal,
};
use jiff::{
    SignedDuration,
    Timestamp,
};

use crate::{
    answer::{
        Answer,
        Asking,
    },
    envelope::{
        EndedRoute,
        FindAsk,
        FindRoute,
        FoundMail,
        InboxAsk,
        InboxRoute,
        LentRoute,
        MessageId,
        ReadRoute,
        Received,
        ShowRoute,
    },
    files::{
        Described,
        Files,
    },
    members::{
        Reach,
        Staff,
    },
    messages::{
        record::{
            MergeLine,
            Sent,
        },
        room::Room,
    },
    msg::delivered::{
        Deliveries,
        Seen,
    },
    queue::{
        Item,
        LastMergeLinesRoute,
        MergeLinesRoute,
        OpenRoute,
        Owing,
        StandingLinesRoute,
    },
};

/// How much older than a message logged before it one may be: each gets its time before it waits for its place in the
/// log.
const STRAY: SignedDuration = SignedDuration::from_hours(1);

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
    /// The files that messages from a chat name.
    pub files: Files,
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
}

impl Files {
    /// `messages` as their recipients receive them, each recipient labelled as `reach` names it.
    pub(crate) fn received(
        &self,
        reach: &Reach,
        messages: &[Sent],
    ) -> Result<Vec<Received>, Refusal> {
        messages
            .iter()
            .map(|sent| self.shown(reach, sent))
            .collect()
    }

    /// `sent` as its recipients receive it, each labelled as `reach` names it. Below one from a chat stands which of its
    /// files is deleted: its words are those it was sent with.
    fn shown(&self, reach: &Reach, sent: &Sent) -> Result<Received, Refusal> {
        let unshown = |why: &dyn Display| {
            Refusal::new(format!("message {} cannot be shown: {why}", sent.id))
        };
        let mut received =
            Received::of(sent, &reach.directory).map_err(|e| unshown(&e))?;
        for file in sent.files.iter().filter(|_| sent.is_from_chat()) {
            if self.path(&file.sum).map_err(|e| unshown(&e))?.is_none() {
                let deleted = format!("\nfile deleted: {}", Described(file));
                received.message.text.push_str(&deleted);
            }
        }
        Ok(received)
    }
}

impl FindAsk {
    /// Whether it describes `message`; its own words are case-folded.
    fn describes(&self, message: &Received) -> bool {
        let from = |member: &MemberName| message.message.envelope.name == *member;
        let to = |member: &MemberName| {
            message.labels.iter().any(|label| label == member.as_str())
        };
        let text = message.message.text.fold();
        self.with
            .as_ref()
            .is_none_or(|member| from(member) || to(member))
            && self.from.as_ref().is_none_or(from)
            && self.to.as_ref().is_none_or(to)
            && self
                .since
                .is_none_or(|since| Timestamp::from(message.at) >= since)
            && self.words.iter().all(|word| text.contains(word))
    }

    /// Whether every message logged before `sent` is older than what is asked for.
    fn ends_at(&self, sent: &Sent) -> bool {
        let older = |since: Timestamp| since.duration_since(sent.at.into()) > STRAY;
        self.since.is_some_and(older)
    }
}

impl Answer<FindRoute> for Reading {
    /// The log's files are read once the lock is let go, a message at a time, and at most `limit` of them are held, back to
    /// the moment asked for. Each
    /// one it answers is read again as `co msg show` reads it, so a line rewritten in place refuses the answer.
    fn answer(&self, asking: &Asking, mut ask: FindAsk) -> Result<FoundMail, Refusal> {
        for word in &mut ask.words {
            *word = word.fold();
        }
        let reach = self.reach()?;
        let mut found = Ok(FoundMail {
            more: false,
            newest: VecDeque::new(),
        });
        let member = asking.member.as_str();
        let written = self.room.read(|mailroom| mailroom.written_for(member));
        written
            .newest_of(&[member], |sent| {
                let Ok(mail) = &mut found else { return false };
                if ask.ends_at(&sent) {
                    return false;
                }
                match self.files.shown(&reach, &sent) {
                    Ok(message) if ask.describes(&message) => {
                        mail.more = mail.newest.len() == ask.limit;
                        if !mail.more {
                            mail.newest.push_front(message);
                        }
                        !mail.more
                    }
                    Ok(_) => true,
                    Err(refusal) => {
                        found = Err(refusal);
                        false
                    }
                }
            })
            .map_err(|e| Refusal::new(format!("the daemon's log cannot be read: {e}")))?;
        let found = found?;
        for message in &found.newest {
            self.room.message(message.message.envelope.id)?;
        }
        Ok(found)
    }
}

impl Answer<InboxRoute> for Reading {
    /// The caller's unread messages, oldest first, from the fold; with `all`, every message to or from it, read from
    /// the log's files once the lock is let go; with `after`, only those numbered above it. What its conversation read
    /// since it was delivered is read first.
    fn answer(&self, asking: &Asking, ask: InboxAsk) -> Result<Vec<Received>, Refusal> {
        self.deliveries
            .settle(asking, Seen::In(None), &self.room, self.now());
        let reach = self.reach()?;
        let member = asking.member.as_str();
        let mut messages = if ask.all {
            let written = self.room.read(|mailroom| mailroom.written_for(member));
            written.messages(member).map_err(|e| {
                Refusal::new(format!("the daemon's log cannot be read: {e}"))
            })?
        } else {
            self.room.read(|mailroom| {
                mailroom
                    .inbox(member)
                    .unread()
                    .cloned()
                    .collect::<Vec<Sent>>()
            })
        };
        if let Some(after) = ask.after {
            messages.retain(|sent| sent.id > after);
        }
        self.files.received(&reach, &messages)
    }
}

impl Answer<ShowRoute> for Reading {
    /// The message `id` when the caller sent or received it, or asked what it answers; another member's message refuses as a missing one does,
    /// so an id tells the caller nothing of mail not its own.
    fn answer(&self, asking: &Asking, id: MessageId) -> Result<Received, Refusal> {
        let reach = self.reach()?;
        let member = asking.member.as_str();
        let missing = || Refusal::new(format!("no message {id} of yours"));
        let found = self.room.message(id)?.ok_or_else(missing)?;
        if !self.room.opens(member, &found)? {
            return Err(missing());
        }
        self.files.shown(&reach, &found)
    }
}

impl Answer<ReadRoute> for Reading {
    /// Marks read each of the caller's unread messages `ids` names, in one append, and answers those it marked.
    fn answer(
        &self,
        asking: &Asking,
        ids: Vec<MessageId>,
    ) -> Result<Vec<MessageId>, Refusal> {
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
        self.deliveries
            .settle(asking, Seen::Ended, &self.room, self.now());
        Ok(())
    }
}

impl Answer<MergeLinesRoute> for Reading {
    /// The lines in the order asked, for any caller: a line names a pull request and a head, never its author's words.
    fn answer(
        &self,
        _asking: &Asking,
        ids: Vec<MessageId>,
    ) -> Result<Vec<MergeLine>, Refusal> {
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
    fn answer(
        &self,
        _asking: &Asking,
        pr: PullRequestRef,
    ) -> Result<Vec<MergeLine>, Refusal> {
        Ok(self
            .room
            .read(|mailroom| mailroom.last_merge_lines(&pr).cloned().collect()))
    }
}

impl Answer<StandingLinesRoute> for Reading {
    /// For any caller, as [`MergeLinesRoute`] is.
    fn answer(&self, _asking: &Asking, (): ()) -> Result<Vec<MergeLine>, Refusal> {
        Ok(self
            .room
            .read(|mailroom| mailroom.unstarted_lines().cloned().collect()))
    }
}

impl Answer<LentRoute> for Reading {
    fn answer(&self, asking: &Asking, (): ()) -> Result<bool, Refusal> {
        Ok(self.staff.lent()?.contains_key(asking.member.as_str()))
    }
}

impl Answer<OpenRoute> for Reading {
    /// The caller's open items, each message once: those to it that it has not read, oldest first, a delivery its
    /// conversation holds by now being read; then, while the ask gate stands, each ask logged after the gate
    /// that it read and has not answered, handed on or parked, or whose park's event came; then each closed
    /// task whose close left it owing its answer on what it learned, which `co memory learned` clears. While its chat holds a
    /// lent conversation, only what that is asked and has not read: the member's own items wait for its own one.
    fn answer(&self, asking: &Asking, (): ()) -> Result<Vec<Item>, Refusal> {
        let now = self.now();
        let looked = self
            .deliveries
            .settle(asking, Seen::In(None), &self.room, now);
        let as_open = |sent: &Sent| {
            Some(Item::Unread {
                id: sent.id,
                from: sent.member()?,
                at: sent.at,
                wake: sent.wakes(),
                quiet: sent.quiet(),
                landed: looked
                    .transcript
                    .clone()
                    .filter(|_| looked.landed.contains(&sent.id)),
            })
        };
        if let Some(&since) = self.staff.lent()?.get(asking.member.as_str()) {
            return Ok(self.room.read(|mailroom| {
                let inbox = mailroom.inbox(asking.member.as_str());
                let asked = inbox.unread().filter(|sent| sent.reaches_lent(since));
                asked.filter_map(as_open).collect()
            }));
        }
        let (unread, mut asks, parts) = self.room.read(|mailroom| {
            let inbox = mailroom.inbox(asking.member.as_str());
            let unread: Vec<Sent> = inbox.unread().cloned().collect();
            let asks: Vec<Item> = inbox
                .queue()
                .filter(|ask| {
                    mailroom.gates(ask.id) && !unread.iter().any(|sent| sent.id == ask.id)
                })
                .filter_map(|ask| {
                    Some(Item::Ask {
                        id: ask.id,
                        from: ask.member()?,
                        at: ask.at,
                        review: mailroom
                            .review_ask(ask)
                            .filter(|_| !mailroom.asks_for_words(ask)),
                        left: Vec::new(),
                    })
                })
                .collect();
            let parts = mailroom.owed_in_parts(asking.member.as_str());
            (unread, asks, parts)
        });
        if !parts.is_empty() {
            let acts = self.owing.acts(&parts)?;
            for item in &mut asks {
                if let Item::Ask { id, left, .. } = item
                    && let Some(owed) = parts.iter().find(|owed| owed.id == *id)
                {
                    *left = acts.left(owed);
                }
            }
        }
        let unread = unread.iter().filter_map(as_open);
        let learned = self.owing.learned(asking.member.as_str())?;
        let learned = learned.into_iter().map(|task| Item::Learned { task });
        Ok(unread.chain(asks).chain(learned).collect())
    }
}
