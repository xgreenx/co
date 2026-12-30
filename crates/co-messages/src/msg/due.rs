//! `msg.due`: every member's messages a ring or a wake is due for, by id alone, as `co watch`'s ringer asks them.
//! An ask waits for the mailroom's next record with its lock let go, so the ringer asks again only once something
//! happened.

use std::{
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
    Refusal,
    daemon::Serves,
};
use co_store::roster::Directory;
use jiff::Timestamp;

use crate::{
    envelope::{
        Due,
        DueAsk,
        DueRoute,
        DueSet,
        MessageId,
        OVERDUE,
        Overdue,
        Prompting,
        WaitRoute,
    },
    members::Staff,
    messages::{
        mailroom::Mailroom,
        record::Sent,
        room::Room,
    },
    msg::{
        asleep::Sleepers,
        window::Window,
    },
};

/// `msg.due`'s answer over the daemon's mailroom, served to any peer of the daemon's socket: the ringer runs as no
/// member, and the answer holds ids alone, no text or sender.
#[derive(Clone)]
pub struct Ringing {
    /// The daemon's mailroom.
    pub room: Arc<Room>,
    /// Who the members are, for each recipient's name.
    pub staff: Arc<dyn Staff>,
    /// Which members sleep, whom no ring goes to.
    pub sleepers: Sleepers,
    /// The daemon's clock, which `until` is read against.
    pub clock: Arc<dyn Clock + Send + Sync>,
}

impl Ringing {
    /// The due set once the mailroom holds a record past `ask.after` or the room counted a normal turn end past
    /// `ask.served`, else at `ask.until`, waiting no longer than
    /// [`WaitRoute::POLL`]. An `until` already past answers at once. A member is due once its quiet window
    /// ([`Window`]) ends, and a notice once it lay unread for [`OVERDUE`]; `opens` is when the next of these comes. A
    /// member that sleeps ([`Sleepers`]) is due nothing. A
    /// recipient keyed by no session, as the log's rows from before members had ids are, has no member to ring and is
    /// left out.
    pub fn due(&self, ask: DueAsk) -> Result<DueSet, Refusal> {
        let now = self.clock.now();
        // An `until` already past leaves no time to wait.
        let left = Duration::try_from(ask.until.duration_since(now)).unwrap_or_default();
        let wait = left.min(WaitRoute::POLL);
        let reach = self.staff.reach()?;
        let directory = &reach.directory;
        let room = &self.room;
        let (seq, mut windows) = room
            .wait(Instant::now() + wait, |mailroom| {
                (mailroom.seq() > ask.after || room.served() > ask.served)
                    .then(|| (mailroom.seq(), Self::windows(mailroom, directory)))
            })
            .unwrap_or_else(|| {
                room.read(|mailroom| (mailroom.seq(), Self::windows(mailroom, directory)))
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
            due,
            overdue,
            opens: opens.map(Timestamp::from),
        })
    }

    /// The unread messages of each member keyed by a session, but for one that only closed tasks name: nothing rings it.
    fn windows(mailroom: &Mailroom, directory: &Directory) -> Vec<Unread> {
        mailroom
            .unread()
            .into_iter()
            .filter(|(key, _)| !directory.is_past(key))
            .filter_map(|(key, inbox)| {
                let window = Window {
                    quiet: directory.quiet(key),
                    rushes: |sent: &Sent| sent.rushes(directory),
                };
                Some(Unread {
                    session: key.parse().ok()?,
                    prompting: inbox.prompting().collect(),
                    ends: window.due(inbox.unread()),
                    notices: inbox
                        .notices()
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
    /// The notices that somebody sent it, each with when it is overdue.
    notices: Vec<(MessageId, At)>,
}

impl Unread {
    /// When more of them are due than at `now`.
    fn opens(&self, now: At) -> impl Iterator<Item = At> {
        let notices = self.notices.iter().map(|(_, overdue)| *overdue);
        self.ends
            .into_iter()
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

impl Serves for Ringing {
    type Route = DueRoute;
    type Error = Refusal;

    fn serve(&self, ask: DueAsk) -> Result<DueSet, Refusal> {
        self.due(ask)
    }
}
