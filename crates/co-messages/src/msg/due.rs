//! Every member's messages a ring or a wake is due for, by id alone, as the ringer asks for them. An ask waits for the
//! mailroom's next record, or a write to the store, with the lock let go, so the ringer asks again only once something
//! happened.

use std::{
    collections::BTreeMap,
    sync::Arc,
    time::{
        Duration,
        Instant,
    },
};

use co_core::{
    At,
    Clock,
    CompanySession,
    MemberName,
    Refusal,
};
use co_store::roster::Directory;
use jiff::Timestamp;

use crate::{
    envelope::{
        MessageId,
        OVERDUE,
        Seq,
        WaitRoute,
    },
    members::Staff,
    messages::{
        mailroom::Mailroom,
        record::Sent,
        room::{
            Part,
            Room,
        },
    },
    msg::{
        asleep::Sleepers,
        wait::LOOK,
        window::Window,
    },
};

/// One member's messages a ring is due for, by id alone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Due {
    /// The member, as the daemon's directory labels it: its session name, else its session.
    pub name: MemberName,
    /// The member's session, which its messages are kept under: the one a ring of them reaches, whichever session
    /// `name` names by then.
    pub session: CompanySession,
    /// Its unread messages in the daemon's range that prompt: an ask, an offer, an answer to its own ask, the watcher's
    /// notice.
    pub ids: Vec<Prompting>,
}

/// A member's notices that lay unread for [`OVERDUE`]: they wake it where no session of it runs, and ring nobody.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Overdue {
    /// The member's name.
    pub name: MemberName,
    /// Its session.
    pub session: CompanySession,
    /// The notices, in the order logged.
    pub ids: Vec<MessageId>,
}

/// An unread message that prompts its member.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Prompting {
    /// The message.
    pub id: MessageId,
    /// Whether it also rings the member's launcher; a Claude member is woken for every prompting message.
    pub summons: bool,
}

/// What the ringer asks: what is due once the mailroom has appended past `after`, a normal turn end counted past
/// `served` or a write to the store past `stored`, else at `until`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DueAsk {
    /// The append the last answer was as of; a log past it answers at once.
    pub after: Seq,
    /// The count of normal turn ends the last answer was as of.
    pub served: u64,
    /// The count of writes to the store the last answer was as of: the owner's hold is one.
    pub stored: u64,
    /// When to answer with none of these; no ask waits longer than [`WaitRoute::POLL`].
    pub until: Timestamp,
}

/// Every member's messages a ring is due for, as of one append.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DueSet {
    /// The append this set is as of, the next ask's `after`.
    pub seq: Seq,
    /// How many normal turn ends members' Stop hooks counted: a rise says the plan answers again.
    pub served: u64,
    /// How many writes to the store were counted.
    pub stored: u64,
    /// Each member with messages due, all of them, not a change since `after`.
    pub due: Vec<Due>,
    /// Each member with overdue notices, which prompt nobody.
    pub overdue: Vec<Overdue>,
    /// When the next member's quiet window ends, or a notice gets overdue, with no append. None while nothing waits
    /// for a time.
    pub opens: Option<Timestamp>,
}

/// Who knows what is due.
pub trait TellsDue: Send + Sync {
    /// The answer to `ask`, once it is due.
    fn due(&self, ask: DueAsk) -> Result<DueSet, Refusal>;
}

/// What is due by the daemon's mailroom.
#[derive(Clone)]
pub struct Dues {
    /// The daemon's mailroom.
    pub room: Arc<Room>,
    /// Who the members are, for each recipient's name.
    pub staff: Arc<dyn Staff>,
    /// Which members sleep, whom no ring goes to.
    pub sleepers: Sleepers,
    /// The daemon's clock, which `until` is read against.
    pub clock: Arc<dyn Clock + Send + Sync>,
}

impl Dues {
    /// The unread messages of each member keyed by a session, but for one that only closed tasks name: nothing rings it.
    /// Of those whose chats are `lent`, what reaches these at `now`.
    fn windows(
        mailroom: &Mailroom,
        directory: &Directory,
        (lent, now): (&BTreeMap<String, At>, Timestamp),
    ) -> Vec<Unread> {
        mailroom
            .unread()
            .into_iter()
            .filter(|(key, _)| !directory.is_past(key))
            .filter_map(|(key, inbox)| {
                let window = Window {
                    quiet: directory.quiet(key),
                    rushes: |sent: &Sent| sent.rushes(directory),
                };
                let since = lent.get(key);
                let reaches =
                    |sent: &&Sent| since.is_none_or(|since| sent.reaches_lent(*since));
                let withheld: Vec<MessageId> = inbox
                    .unread()
                    .filter(|sent| !reaches(sent))
                    .map(|sent| sent.id)
                    .collect();
                Some(Unread {
                    session: key.parse().ok()?,
                    prompting: inbox
                        .prompting()
                        .filter(|one| !withheld.contains(&one.id))
                        .collect(),
                    ends: window.due(inbox.unread().filter(reaches)),
                    // No record of the mailroom tells the end of the loan.
                    again: (!withheld.is_empty()).then(|| At::from(now + LOOK)),
                    notices: inbox
                        .notices()
                        .filter(reaches)
                        .map(|sent| (sent.id, sent.at + OVERDUE))
                        .collect(),
                })
            })
            .collect()
    }
}

/// A member's unread messages, each with when a ring may be due for it.
struct Unread {
    session: CompanySession,
    /// Those that prompt it, all due once its quiet window ends.
    prompting: Vec<Prompting>,
    /// When that window ends; none where nothing prompts it.
    ends: Option<At>,
    /// When a chat with a lent conversation is looked at again for what waits for its own one.
    again: Option<At>,
    /// The notices that somebody sent it, each with when it is overdue.
    notices: Vec<(MessageId, At)>,
}

impl Unread {
    /// When more of them are due than at `now`.
    fn opens(&self, now: At) -> impl Iterator<Item = At> {
        let notices = self.notices.iter().map(|(_, overdue)| *overdue);
        self.ends
            .into_iter()
            .chain(self.again)
            .chain(notices)
            .filter(move |at| *at > now)
    }

    /// Those a ring is due for at `now`, under the name that `directory` gives the member; none where nothing is.
    fn due(self, now: At, directory: &Directory) -> Option<Due> {
        self.ends.filter(|ends| *ends <= now)?;
        Some(Due {
            name: directory.name_of(&self.session),
            session: self.session,
            ids: self.prompting,
        })
    }

    /// Its notices overdue at `now`, under that name; none where none is.
    fn overdue(&self, now: At, directory: &Directory) -> Option<Overdue> {
        let overdue = self.notices.iter().filter(|(_, overdue)| *overdue <= now);
        let ids: Vec<MessageId> = overdue.map(|(id, _)| *id).collect();
        (!ids.is_empty()).then(|| Overdue {
            name: directory.name_of(&self.session),
            session: self.session.clone(),
            ids,
        })
    }
}

impl TellsDue for Dues {
    /// The due set once the mailroom holds a record past `ask.after` or the room counted a normal turn end past
    /// `ask.served` or a write to the store past `ask.stored`, else at `ask.until`, waiting no longer than
    /// [`WaitRoute::POLL`]. An `until` already past answers at once. A member is due once its quiet window
    /// ([`Window`]) ends, and a notice once it lay unread for [`OVERDUE`]; `opens` is when the next of these comes. A
    /// member that sleeps ([`Sleepers`]) is due nothing, and one whose chat holds a lent conversation only what reaches that:
    /// a ring for all else would count as heard. A
    /// recipient keyed by no session, as the log's rows from before members had ids are, has no member to ring and is
    /// left out.
    fn due(&self, ask: DueAsk) -> Result<DueSet, Refusal> {
        let now = self.clock.now();
        // An `until` already past leaves no time to wait.
        let left = Duration::try_from(ask.until.duration_since(now)).unwrap_or_default();
        let wait = left.min(WaitRoute::POLL);
        let reach = self.staff.reach()?;
        let directory = &reach.directory;
        let room = &self.room;
        room.wait(Instant::now() + wait, |mailroom| {
            let moved =
                room.served() > ask.served || room.moves(Part::Store) > ask.stored;
            (mailroom.seq() > ask.after || moved).then_some(())
        });
        let stored = room.moves(Part::Store);
        // A chat may have been lent meanwhile.
        let lent = self.staff.lent()?;
        let now = self.clock.now();
        let (seq, mut windows) = room.read(|mailroom| {
            let windows = Self::windows(mailroom, directory, (&lent, now));
            (mailroom.seq(), windows)
        });
        let members = windows.iter().map(|unread| unread.session.as_str());
        let asleep = self.sleepers.among(directory, members);
        windows.retain(|unread| !asleep.contains(unread.session.as_str()));
        let served = room.served();
        let now = At::from(self.clock.now());
        let opens = windows.iter().flat_map(|unread| unread.opens(now)).min();
        let overdue = windows
            .iter()
            .filter_map(|unread| unread.overdue(now, directory))
            .collect();
        let due = windows
            .into_iter()
            .filter_map(|unread| unread.due(now, directory))
            .collect();
        Ok(DueSet {
            seq,
            served,
            stored,
            due,
            overdue,
            opens: opens.map(Timestamp::from),
        })
    }
}
