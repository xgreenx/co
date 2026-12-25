//! What the duty that calls the reviewers shows others: the open seats of each request it follows, by which an author's
//! ask by hand is refused; and what it hears of GitHub.

use std::collections::{BTreeMap, BTreeSet};
use std::convert::Infallible;
use std::fmt;
use std::io;
use std::mem;
use std::slice;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use co_core::daemon::{Route, Serves};
use co_core::{At, Group, PullRequestRef, Refusal, Repo, Sha, Whole as _};
use co_messages::answer::Answer;
use co_messages::envelope::{Asking, Kind, Outgoing, SendRoute, SentTo};
use co_messages::messages::room::{Part, Room};
use co_messages::send::Sending;
use co_store::task::Turn;
use serde::{Deserialize, Serialize};

use super::EVERY;
use crate::duty::News;
use crate::event::GitHubEvent;
use crate::hook::Kind as EventKind;
use crate::prs::Hears;

/// A review seat of a request that no verdict fills at its newest commit.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenSeat {
    /// The positions that fill it.
    pub group: Group,
    /// The sessions of the members that can fill it; kept in the daemon.
    #[serde(skip)]
    pub readers: BTreeSet<String>,
    /// How its call stands.
    pub call: SeatCall,
}

/// How the call of a seat stands.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SeatCall {
    /// It is out.
    Called {
        /// Whom it asks, by name.
        name: String,
        /// Since when.
        since: At,
    },
    /// It goes out once the checks pass at the newest commit.
    Waits,
}

/// An open request that is ready for its reviews.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Followed {
    /// The session of the member that linked it.
    pub author: String,
    /// Its open seats.
    pub seats: Vec<OpenSeat>,
}

/// The requests whose reviewers the duty calls, as its last pass left them.
#[derive(Clone, Debug, Default)]
pub struct CallBoard(Arc<Mutex<BTreeMap<PullRequestRef, Followed>>>);

impl CallBoard {
    /// Shows `followed` in place of what the pass before left.
    pub(crate) fn show(&self, followed: BTreeMap<PullRequestRef, Followed>) {
        *self.0.lock().whole() = followed;
    }

    /// The open seats of `pr`; none where the duty calls nobody for it.
    pub fn seats(&self, pr: &PullRequestRef) -> Option<Followed> {
        self.0.lock().whole().get(pr).cloned()
    }
}

/// `calls.read`: the open seats of a request whose reviewers are called; none of any other request.
pub struct CallsRoute;

impl Route for CallsRoute {
    const NAME: &'static str = "calls.read";
    type Ask = PullRequestRef;
    type Answer = Vec<OpenSeat>;
    const WRITES: bool = false;
}

impl Serves for CallBoard {
    type Route = CallsRoute;
    type Error = Infallible;

    fn serve(&self, pr: PullRequestRef) -> Result<Vec<OpenSeat>, Infallible> {
        Ok(self.seats(&pr).map(|followed| followed.seats).unwrap_or_default())
    }
}

impl fmt::Display for OpenSeat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let positions = Turn::positions(slice::from_ref(&self.group));
        match &self.call {
            SeatCall::Called { name, since } => write!(f, "{positions}: {name}, called at {since}"),
            SeatCall::Waits => write!(f, "{positions}: called once the checks pass"),
        }
    }
}

/// `msg.send` where the duty calls the reviewers: an author's own new ask of a member of an open seat is refused.
pub struct CalledSends {
    /// What sends.
    pub sending: Sending,
    /// The open seats.
    pub board: CallBoard,
}

impl Answer<SendRoute> for CalledSends {
    fn answer(&self, asking: &Asking, ask: Outgoing) -> Result<SentTo, Refusal> {
        if let Some(refusal) = self.refused(asking, &ask)? {
            return Err(refusal);
        }
        Answer::<SendRoute>::answer(&self.sending, asking, ask)
    }
}

impl CalledSends {
    /// Why `ask` does not go out: it asks for a review whose seat is the duty's to call.
    fn refused(&self, asking: &Asking, ask: &Outgoing) -> Result<Option<Refusal>, Refusal> {
        if ask.kind != Kind::Ask || ask.merge.is_some() {
            return Ok(None);
        }
        let Some(pr) = PullRequestRef::sole_link(&ask.text) else {
            return Ok(None);
        };
        let Some(followed) = self.board.seats(&pr).filter(|it| it.author == asking.member.as_str()) else {
            return Ok(None);
        };
        let reach = self.sending.staff.reach()?;
        let to = reach.directory.resolve(&ask.address)?;
        let sits = |seat: &&OpenSeat| to.iter().any(|member| seat.readers.contains(member));
        let Some(seat) = followed.seats.iter().find(sits) else {
            return Ok(None);
        };
        let positions = Turn::positions(slice::from_ref(&seat.group));
        Ok(Some(Refusal::new(match &seat.call {
            SeatCall::Called { name, since } => {
                let id = seat.readers.iter().find_map(|member| {
                    self.sending.room.read(|mailroom| {
                        let inbox = mailroom.inbox(member);
                        inbox.reviews_asked(&pr, &followed.author).next().map(|sent| sent.id)
                    })
                });
                let about = id.map_or_else(String::new, |id| {
                    format!(" A question about it: `co msg send {name} --re {id}`.")
                });
                format!("`co` called {name} for the {positions} seat of {pr} at {since}: ask nobody by hand.{about}")
            }
            SeatCall::Waits => format!(
                "`co` calls the {positions} of {pr} once the checks pass at its newest commit: ask nobody by hand."
            ),
        })))
    }
}

/// The requests and the commits that GitHub's events named since the duty last looked.
#[derive(Debug, Default)]
pub(crate) struct Named {
    pub(crate) requests: BTreeSet<PullRequestRef>,
    pub(crate) commits: BTreeSet<(Repo, Sha)>,
}

/// What hears of the requests at GitHub.
#[derive(Clone)]
pub struct CallNews {
    room: Arc<Room>,
    named: Arc<Mutex<Named>>,
    /// How many events came.
    heard: Arc<AtomicU64>,
}

impl CallNews {
    /// What hears of them, over the room whose tasks the duty follows too.
    pub fn of(room: Arc<Room>) -> CallNews {
        CallNews {
            room,
            named: Arc::default(),
            heard: Arc::default(),
        }
    }

    /// What was named since the last look.
    pub(crate) fn take(&self) -> Named {
        mem::take(&mut *self.named.lock().whole())
    }
}

impl Hears for CallNews {
    fn hear(&self, event: &GitHubEvent) {
        // The end of a run is told by an event of its own.
        let told = matches!(
            event.kind,
            EventKind::PullRequest | EventKind::CheckSuite | EventKind::CheckRun
        );
        if event.going || !told {
            return;
        }
        let mut named = self.named.lock().whole();
        if let Some(number) = event.number {
            let repo = event.repo.clone();
            named.requests.insert(PullRequestRef { repo, number });
        }
        if let Some(head) = &event.head {
            named.commits.insert((event.repo.clone(), head.clone()));
        }
        drop(named);
        self.heard.fetch_add(1, Ordering::SeqCst);
        self.room.wake();
    }
}

/// What wakes the duty: a change of the tasks or the staff, or an event of GitHub's.
pub(crate) struct Moved {
    news: CallNews,
    seen: Option<[u64; 2]>,
}

impl Moved {
    /// One whose first wait ends at once.
    pub(crate) fn of(news: CallNews) -> Moved {
        Moved { news, seen: None }
    }
}

impl News for Moved {
    fn wait(&mut self) -> io::Result<()> {
        loop {
            let (CallNews { room, heard, .. }, seen) = (&self.news, self.seen);
            let now = room.wait(Instant::now() + EVERY, |_| {
                let now = [heard.load(Ordering::SeqCst), room.moves(Part::Store)];
                (seen != Some(now)).then_some(now)
            });
            if now.is_some() {
                self.seen = now;
                return Ok(());
            }
        }
    }
}
