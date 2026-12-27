//! `page.follow`: which parts of the page changed since its caller last read them.

use std::{
    sync::{
        Arc,
        atomic::{
            AtomicUsize,
            Ordering,
        },
    },
    time::{
        Duration,
        Instant,
    },
};

use co_core::{
    At,
    Refusal,
    daemon::{
        Route,
        Serves,
    },
};
use co_messages::{
    envelope::Seq,
    messages::{
        mailroom::Mailroom,
        room::{
            Part,
            Room,
        },
    },
};
use serde::{
    Deserialize,
    Serialize,
};

/// Why nothing is told once the changes are heard no more: what stands still would pass an old page off as the present one.
pub(crate) const DEAF: &str = "the daemon hears no change of the tasks and the sessions any more; its log says why, and a \
                               restart mends it";

/// `page.follow`: the parts' marks once one of them moved.
pub struct FollowRoute;

impl FollowRoute {
    /// The longest one ask waits, so a caller that went away holds the daemon's thread no longer.
    pub const POLL: Duration = Duration::from_secs(60);
    /// How many asks wait at once; one more is refused.
    pub const WAITS: usize = 4;
}

impl Route for FollowRoute {
    const NAME: &'static str = "page.follow";
    type Ask = Follow;
    type Answer = Followed;
    const WRITES: bool = false;
}

/// One `page.follow` poll.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Follow {
    /// The marks the caller holds; none before its first.
    pub known: Option<Marks>,
    /// How long it may wait, at most [`FollowRoute::POLL`].
    pub poll: Duration,
}

/// What a `page.follow` poll found.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Followed {
    /// The marks as they stand, which the caller does not hold.
    Marks(Marks),
    /// The poll ended with no change.
    Unchanged,
}

/// One mark for each part of the page: another value than the one held says that the part may have changed. A caller
/// takes the marks first and reads the parts after, so a change in between moves a mark again.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Marks {
    /// When the daemon started: the marks of another daemon say nothing of this one's.
    pub started: At,
    /// The messages: each one sent, handed on, parked or read.
    pub mail: Seq,
    /// The tasks and the decisions.
    pub store: u64,
    /// The members' sessions: one that starts, ends, begins a turn or ends one.
    pub staff: u64,
    /// The items on the owner's list, the answers to them and where their buttons stand. A blocker stands in its task, so it moves `store`.
    pub waits: u64,
    /// The pull requests, by GitHub's events.
    pub prs: u64,
    /// What the page never shows.
    pub unnamed: u64,
    /// Whether this machine builds quietly.
    pub quiet: u64,
    /// The last look at the machine's disk.
    pub disk: u64,
    /// The deployments that go on. One that ends stands in its task, so it moves `store` too.
    pub deploys: u64,
    /// The test runs.
    pub runs: u64,
}

/// The `page.follow` route's handler.
pub struct Follows {
    room: Arc<Room>,
    started: At,
    waiting: AtomicUsize,
}

impl Follows {
    /// The follower of `room`'s parts, of a daemon that started at `started`.
    pub fn of(room: Arc<Room>, started: At) -> Follows {
        Follows {
            room,
            started,
            waiting: AtomicUsize::new(0),
        }
    }

    fn marks(&self, mailroom: &Mailroom) -> Marks {
        Marks {
            started: self.started,
            mail: mailroom.seq(),
            store: self.room.moves(Part::Store),
            staff: self.room.moves(Part::Staff),
            waits: mailroom.list_changes()
                + self.room.moves(Part::Buttons)
                + self.room.moves(Part::Conflicts)
                + self.room.moves(Part::Answers),
            prs: self.room.moves(Part::Prs),
            unnamed: self.room.moves(Part::Unnamed),
            quiet: self.room.moves(Part::Quiet),
            disk: self.room.moves(Part::Disk),
            deploys: self.room.moves(Part::Deploys),
            runs: self.room.moves(Part::Runs),
        }
    }
}

impl Serves for Follows {
    type Route = FollowRoute;
    type Error = Refusal;

    /// The marks at once when the caller holds none or others, else once one moves, until the poll ends. Refused once
    /// the changes are heard no more.
    fn serve(&self, Follow { known, poll }: Follow) -> Result<Followed, Refusal> {
        let waiting = Waiting::of(&self.waiting, FollowRoute::WAITS)?;
        let deadline = Instant::now() + poll.min(FollowRoute::POLL);
        let moved = self.room.wait(deadline, |mailroom| {
            if self.room.deaf() {
                return Some(Err(Refusal::new(DEAF)));
            }
            let marks = self.marks(mailroom);
            (known != Some(marks)).then_some(Ok(marks))
        });
        drop(waiting);
        moved.map_or(Ok(Followed::Unchanged), |found| found.map(Followed::Marks))
    }
}

/// One ask's place among those that wait, given back when it is dropped.
pub(crate) struct Waiting<'w>(&'w AtomicUsize);

impl Waiting<'_> {
    /// A place, while fewer than `most` are taken.
    pub(crate) fn of(waiting: &AtomicUsize, most: usize) -> Result<Waiting<'_>, Refusal> {
        waiting
            .try_update(Ordering::SeqCst, Ordering::SeqCst, |taken| {
                (taken < most).then_some(taken + 1)
            })
            .map(|_| Waiting(waiting))
            .map_err(|_| {
                Refusal::new(format!(
                    "{most} asks follow the page already; ask again once one ended"
                ))
            })
    }
}

impl Drop for Waiting<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}
