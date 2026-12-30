//! Which members sleep: put to rest, with nothing in hand. Nothing wakes them; their messages wait unread until their rest
//! ends.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    sync::Arc,
};

use co_core::{
    Refusal,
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
use crate::messages::room::Room;

/// What tells a sleeping member from one at rest that still ends what it has in hand.
#[derive(Clone)]
pub struct Sleepers {
    /// The daemon's mailroom, for the asks in a member's hands.
    pub room: Arc<Room>,
    /// The rows and requests in a member's hands.
    pub rows: Arc<dyn HaveRows>,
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
        match self.in_hand() {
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
