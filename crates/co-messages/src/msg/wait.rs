//! `msg.wait`: what `co msg wait` polls for. A poll answers the caller's unread messages once one of them is due, or
//! none once the poll's time is up. A message unread when the wait starts ends it [`LOOK`] later, which leaves the hook
//! of the call that started the wait the time to deliver it. A message still unread once due ends the wait, but one
//! whose text its conversation holds by then ends none: the model read it, or is about to.

use std::{
    sync::Arc,
    time::{
        Duration,
        Instant,
    },
};

use co_core::{
    Clock,
    CompanySession,
    MemberName,
    Refusal,
};
use jiff::Timestamp;

use crate::{
    answer::{
        Answer,
        Asking,
    },
    envelope::{
        Arrived,
        WaitAsk,
        WaitRoute,
    },
    messages::{
        mailroom::Mailroom,
        record::{
            MessageId,
            Sent,
        },
        room::Room,
    },
    msg::{
        delivered::{
            Deliveries,
            Seen,
        },
        window::Window,
    },
};

/// How long past its recipient's quiet window a message that prompts waits before it ends a wait, so a mod
/// that delivers hands it to a session that is up first, and a session that read it is not woken again.
pub const GRACE: Duration = Duration::from_secs(60);

/// How often a poll looks again, while a message that prompts is unread, at what the mailroom does not hold and other
/// processes end: a stop lifted, a wake ended. A message logged, or a moment the clock makes one due, ends the wait
/// sooner.
pub const LOOK: Duration = Duration::from_secs(5);

/// What a wait or a prompt reads beyond the mailroom: the owner's hold, quiet windows,
/// stops and wakes. The answer asks it
/// only with the mailroom's lock let go.
pub trait Hearing: Send + Sync {
    /// The company as it stands now, read once for one look at a member's messages.
    fn look(&self) -> Box<dyn Heard + '_>;
}

/// One look's view of the company, read once: each question the look asks is answered from that read, so a look
/// judges all its messages against one state of the company.
pub trait Heard {
    /// Whether `sent` reaches `member` now: every message, or while the owner's hold stands only the managers'
    /// and the watcher's word of the hold. A chat that holds a lent conversation hears what that is asked, and nothing of its
    /// member's own.
    fn heard(&self, member: &CompanySession, sent: &Sent) -> bool;

    /// How long `member` stays quiet after a message before a wait wakes it: the longest of its roles' windows.
    fn quiet(&self, member: &CompanySession) -> Duration;

    /// Whether `sent` ends its recipient's quiet window at once: [`Sent::rushes`] by the company's members.
    fn rushes(&self, sent: &Sent) -> bool;

    /// Whether a person's stop of `member` stands, or cannot be told.
    fn stopped(&self, member: &CompanySession) -> bool;

    /// Whether a watcher's wake of `member`'s session runs now, which has its messages, or cannot be told.
    fn in_wake(&self, member: &CompanySession) -> bool;

    /// Whether `member` sleeps: it was put to rest, has no open request and owes no answer.
    fn asleep(&self, member: &CompanySession) -> bool;

    /// Whether something keeps `member` from its mail now: its sleep, a watcher's wake of its session, or a person's stop
    /// of it.
    fn kept(&self, member: &CompanySession) -> bool {
        self.asleep(member) || self.in_wake(member) || self.stopped(member)
    }
}

/// `msg.wait`'s answer, over the daemon's mailroom.
pub struct Wait {
    room: Arc<Room>,
    hearing: Arc<dyn Hearing>,
    deliveries: Arc<Deliveries>,
    clock: Arc<dyn Clock + Send + Sync>,
    every: Duration,
}

/// What one look at a member's unread messages found.
enum Look {
    /// One is due: the poll answers them all.
    Due(Arrived),
    /// None is due; the moment the clock alone makes one due, if any.
    Until(Option<Timestamp>),
}

impl Wait {
    /// The answer over `room`, reading the rest through `hearing` and `deliveries`, its time told by `clock`; it looks
    /// again `every` so often, in the daemon each [`LOOK`].
    pub fn new(
        room: Arc<Room>,
        hearing: Arc<dyn Hearing>,
        deliveries: Arc<Deliveries>,
        clock: Arc<dyn Clock + Send + Sync>,
        every: Duration,
    ) -> Wait {
        Wait {
            room,
            hearing,
            deliveries,
            clock,
            every,
        }
    }

    /// One look at the asking member's unread messages at `now`: the heard ones, once one that prompts is past the
    /// member's quiet window and [`GRACE`], or at once when `all` are due, while neither its sleep, a stop nor a wake keeps
    /// the member. A notice that rides never ends a wait alone, and rides with one that does: while no message that prompts
    /// is unread, nothing of the company is read.
    fn look(
        &self,
        asking: &Asking,
        unread: Vec<Sent>,
        now: Timestamp,
        all: bool,
    ) -> Look {
        if !unread.iter().any(Sent::prompts) {
            return Look::Until(None);
        }
        let member = &asking.member;
        let company = self.hearing.look();
        let heard: Vec<Sent> = unread
            .into_iter()
            .filter(|sent| company.heard(member, sent))
            .collect();
        let window = Window {
            quiet: company.quiet(member),
            rushes: |sent: &Sent| company.rushes(sent),
        };
        let ripe = |sent: &Sent| Timestamp::from(window.ripe(sent) + GRACE);
        let (due, early): (Vec<&Sent>, Vec<&Sent>) = heard
            .iter()
            .filter(|sent| sent.prompts())
            .partition(|sent| all || ripe(sent) <= now);
        let until = early.iter().map(|sent| ripe(sent)).min();
        if due.is_empty() || company.kept(member) {
            return Look::Until(until);
        }
        let mut senders: Vec<MemberName> = Vec::new();
        for sent in &heard {
            if let Some(from) = sent.member().filter(|from| !senders.contains(from)) {
                senders.push(from);
            }
        }
        Look::Due(Arrived {
            ids: heard.iter().map(|sent| sent.id).collect(),
            senders,
            unread: u32::try_from(heard.len()).unwrap_or(u32::MAX),
        })
    }
}

impl Answer<WaitRoute> for Wait {
    /// Looks at once, then again whenever the caller's unread messages change, the clock makes one due, or, while one
    /// that prompts is unread, `every` passes, until one is due or the poll, at most [`WaitRoute::POLL`], is up; the
    /// wait's first poll answers none before `every` passes, or its end when that comes sooner, and then everything
    /// unread. A due message the model answered by now is marked read, and the look runs again; one in the request it
    /// still answers is left out. The mailroom's lock is held only to read the caller's unread messages. The inbox is
    /// the member's, whichever of its sessions asks; while it waits on the room, a send to the member says its session
    /// took the ring.
    fn answer(&self, asking: &Asking, ask: WaitAsk) -> Result<Option<Arrived>, Refusal> {
        let member = &asking.member;
        let started = Instant::now();
        let ends = started + ask.poll.min(WaitRoute::POLL);
        let mut opens = ask.first.then(|| ends.min(started + self.every));
        let unread = |mailroom: &Mailroom| -> Vec<Sent> {
            mailroom.inbox(member.as_str()).unread().cloned().collect()
        };
        let mut looked: Option<Vec<MessageId>> = None;
        let mut next = Instant::now();
        loop {
            let found = self
                .room
                .wait_as(member.as_str(), next, |mailroom| {
                    let ids: Vec<MessageId> = mailroom
                        .inbox(member.as_str())
                        .unread()
                        .map(|sent| sent.id)
                        .collect();
                    (looked.as_ref() != Some(&ids)).then(|| unread(mailroom))
                })
                .unwrap_or_else(|| self.room.read(unread));
            looked = Some(found.iter().map(|sent| sent.id).collect());
            let prompts = found.iter().any(Sent::prompts);
            let now = self.clock.now();
            let at = Instant::now();
            let until = match opens {
                Some(opens) if at < opens => None,
                _ => {
                    let all = opens.take().is_some();
                    let mut look = self.look(asking, found.clone(), now, all);
                    if matches!(look, Look::Due(_)) {
                        let settled = self.deliveries.settle(
                            asking,
                            Seen::In(None),
                            &self.room,
                            now.into(),
                        );
                        if settled.read {
                            looked = None;
                            continue;
                        }
                        if !settled.landed.is_empty() {
                            let rest = found
                                .into_iter()
                                .filter(|sent| !settled.landed.contains(&sent.id));
                            look = self.look(asking, rest.collect(), now, all);
                        }
                    }
                    match look {
                        Look::Due(arrived) => return Ok(Some(arrived)),
                        Look::Until(until) => until,
                    }
                }
            };
            if at >= ends {
                return Ok(None);
            }
            let by_clock = until
                .and_then(|until| Duration::try_from(until.duration_since(now)).ok());
            let again =
                prompts.then(|| at + by_clock.unwrap_or(self.every).min(self.every));
            next = ends.min(again.unwrap_or(ends)).min(opens.unwrap_or(ends));
        }
    }
}
