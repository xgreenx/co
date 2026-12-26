//! `msg.due`: every member's messages a ring is due for, by id alone, as `co watch`'s ringer asks them. An ask waits
//! for the mailroom's next record with its lock let go, so the ringer asks again only once something happened.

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
        Prompting,
        WaitRoute,
    },
    members::Staff,
    messages::{
        mailroom::Mailroom,
        record::Sent,
        room::Room,
    },
    msg::window::Window,
};

/// `msg.due`'s answer over the daemon's mailroom, served to any peer of the daemon's socket: the ringer runs as no
/// member, and the answer holds ids alone, no text or sender.
#[derive(Clone)]
pub struct Ringing {
    /// The daemon's mailroom.
    pub room: Arc<Room>,
    /// Who the members are, for each recipient's name.
    pub staff: Arc<dyn Staff>,
    /// The daemon's clock, which `until` is read against.
    pub clock: Arc<dyn Clock + Send + Sync>,
}

impl Ringing {
    /// The due set once the mailroom holds a record past `ask.after` or the room counted a normal turn end past
    /// `ask.served`, else at `ask.until`, waiting no longer than
    /// [`WaitRoute::POLL`]. An `until` already past answers at once. A member is due once its quiet window
    /// ([`Window`]) ends; `opens` is when the next one does. A recipient keyed by no session, as the log's rows from
    /// before members had ids are, has no member to ring and is left out.
    pub fn due(&self, ask: DueAsk) -> Result<DueSet, Refusal> {
        let now = self.clock.now();
        // An `until` already past leaves no time to wait.
        let left = Duration::try_from(ask.until.duration_since(now)).unwrap_or_default();
        let wait = left.min(WaitRoute::POLL);
        let reach = self.staff.reach()?;
        let directory = &reach.directory;
        let room = &self.room;
        let (seq, windows) = room
            .wait(Instant::now() + wait, |mailroom| {
                (mailroom.seq() > ask.after || room.served() > ask.served)
                    .then(|| (mailroom.seq(), Self::windows(mailroom, directory)))
            })
            .unwrap_or_else(|| {
                room.read(|mailroom| (mailroom.seq(), Self::windows(mailroom, directory)))
            });
        let served = room.served();
        let now = At::from(self.clock.now());
        let (closed, open): (Vec<_>, Vec<_>) =
            windows.into_iter().partition(|(_, _, ends)| *ends <= now);
        let opens = open.iter().map(|(_, _, ends)| Timestamp::from(*ends)).min();
        let due = closed
            .into_iter()
            .map(|(session, ids, _)| Due {
                name: directory.name_of(&session),
                session,
                ids,
            })
            .collect();
        Ok(DueSet {
            seq,
            served,
            due,
            opens,
        })
    }

    /// Each member keyed by a session with lines that prompt, the lines, and when its quiet window ends.
    fn windows(
        mailroom: &Mailroom,
        directory: &Directory,
    ) -> Vec<(CompanySession, Vec<Prompting>, At)> {
        mailroom
            .due()
            .into_iter()
            .filter_map(|(key, ids)| {
                let session = key.parse::<CompanySession>().ok()?;
                let window = Window {
                    quiet: directory.quiet(&key),
                    rushes: |sent: &Sent| sent.rushes(directory),
                };
                let ends = window.due(mailroom.inbox(&key).unread())?;
                Some((session, ids, ends))
            })
            .collect()
    }
}

impl Serves for Ringing {
    type Route = DueRoute;
    type Error = Refusal;

    fn serve(&self, ask: DueAsk) -> Result<DueSet, Refusal> {
        self.due(ask)
    }
}
