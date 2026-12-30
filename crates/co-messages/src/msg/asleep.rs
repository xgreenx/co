//! Which members sleep: put to rest, with no open request and no answer owed. Nothing wakes them; their messages wait unread until their rest
//! ends.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    sync::{
        Arc,
        Mutex,
    },
    time::{
        Duration,
        Instant,
    },
};

use co_core::{
    Refusal,
    Whole as _,
    daemon::{
        Route,
        Serves,
    },
};
use co_store::roster::{
    Directory,
    InHand,
};

use super::held::HaveRows;
use crate::{
    envelope::Seq,
    messages::room::{
        Part,
        Room,
    },
};

/// How long what the members have in hand is kept at most: a request can change with no move that the mailroom counts.
const KEPT: Duration = Duration::from_secs(30);

/// What tells a sleeping member from one at rest that still ends a request or owes an answer.
#[derive(Clone)]
pub struct Sleepers {
    /// The daemon's mailroom, for the asks in a member's hands.
    room: Arc<Room>,
    /// The rows and requests in a member's hands.
    pub rows: Arc<dyn HaveRows>,
    /// What the last reading found.
    kept: Arc<Mutex<Option<Hands>>>,
}

/// What each member had in hand at one reading.
struct Hands {
    /// How far the mailroom, the store and the requests were as it began.
    at: Moves,
    read: Instant,
    hands: Arc<BTreeMap<String, InHand>>,
}

/// How far the mailroom's log is, and how often the store and the requests moved.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Moves {
    log: Seq,
    store: u64,
    requests: u64,
}

impl Moves {
    fn of(room: &Room) -> Moves {
        Moves {
            log: room.read(|mailroom| mailroom.seq()),
            store: room.moves(Part::Store),
            requests: room.moves(Part::Prs),
        }
    }
}

/// `staff.hands`: what each member of the staff has in hand, by its session. It names no caller.
pub struct HandsRoute;

impl Route for HandsRoute {
    const NAME: &'static str = "staff.hands";
    type Ask = ();
    type Answer = BTreeMap<String, InHand>;
    const WRITES: bool = false;
}

impl Serves for Sleepers {
    type Route = HandsRoute;
    type Error = Refusal;

    fn serve(&self, (): ()) -> Result<BTreeMap<String, InHand>, Refusal> {
        self.in_hand()
    }
}

impl Sleepers {
    /// Those that `room` and `rows` tell of.
    pub fn of(room: Arc<Room>, rows: Arc<dyn HaveRows>) -> Sleepers {
        Sleepers {
            room,
            rows,
            kept: Arc::default(),
        }
    }

    /// The same as [`Sleepers::in_hand`], read again only once something moved or [`KEPT`] is over: a parked wait looks
    /// every few seconds for as long as its member sleeps.
    fn lately(&self) -> Result<Arc<BTreeMap<String, InHand>>, Refusal> {
        let at = Moves::of(&self.room);
        let kept = self.kept.lock().whole();
        if let Some(kept) = &*kept
            && kept.at == at
            && kept.read.elapsed() < KEPT
        {
            return Ok(Arc::clone(&kept.hands));
        }
        // The reading takes other locks of the daemon.
        drop(kept);
        let read = Instant::now();
        let hands = Arc::new(self.in_hand()?);
        *self.kept.lock().whole() = Some(Hands {
            at,
            read,
            hands: Arc::clone(&hands),
        });
        Ok(hands)
    }

    /// What each member of the staff has in hand: its rows, its requests, and the asks that it still owes an answer to.
    fn in_hand(&self) -> Result<BTreeMap<String, InHand>, Refusal> {
        let mut hands = self.rows.in_hand()?;
        self.room.read(|mailroom| {
            for (member, ..) in mailroom.in_hands() {
                hands.entry(member.to_owned()).or_default().asks += 1;
            }
            for (member, sent) in mailroom.unread_asks() {
                let oldest = &mut hands.entry(member.to_owned()).or_default().unread;
                *oldest = Some(oldest.map_or(sent.at, |at| at.min(sent.at)));
            }
        });
        Ok(hands)
    }

    /// Those of `members` that sleep: `directory` has them at rest, and nothing is left that they end first. The rows are read only
    /// where one of them rests; where they do not read, nobody sleeps, so that nobody is cut off in the middle.
    pub fn among<'m>(
        &self,
        directory: &Directory,
        members: impl IntoIterator<Item = &'m str>,
    ) -> BTreeSet<String> {
        let mut resting: BTreeSet<String> = members
            .into_iter()
            .filter(|member| directory.resting(member).is_some())
            .map(str::to_owned)
            .collect();
        if resting.is_empty() {
            return resting;
        }
        match self.lately() {
            Ok(hands) => {
                resting.retain(|member| {
                    let hand = hands.get(member).zip(directory.rests.get(member));
                    hand.is_none_or(|(hand, rest)| hand.is_done(rest))
                });
                resting
            }
            Err(error) => {
                tracing::warn!(%error, "co daemon: what each member has in hand did not read, so members at rest are woken");
                BTreeSet::new()
            }
        }
    }
}
