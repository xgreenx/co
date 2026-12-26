//! Which piece of work a member starts next, as the daemon answers it.

use std::sync::{
    Arc,
    Mutex,
};

use co_core::{
    Refusal,
    Whole as _,
    daemon::{
        Caller,
        Handler,
        Reply,
        Route as _,
    },
};
use co_messages::answer::Identify;
use co_review::next_piece::{
    GivenPiece,
    Looking,
    OnTheWay,
    PieceAsk,
    PieceRoute,
};
use co_store::{
    roster::{
        Member,
        Roster,
    },
    store::Store,
};
use co_watch::lastmerge::RipeLooks;
use jiff::Timestamp;
use serde_json::value::RawValue;

use super::{
    moving::Moving,
    pressing::LiveLooks,
};

/// Names members their next pieces, each written into the log of its task once the member has it.
pub struct Pieces {
    /// The company over the daemon's mailroom.
    pub looks: LiveLooks,
    /// The tasks, the decisions and the roster.
    pub store: Arc<Store>,
    /// What moves the members' rows on.
    pub moving: Moving,
    /// Which member asks.
    pub identify: Arc<dyn Identify>,
    /// The pieces that their members don't have yet: many turns can end at once.
    pub on_the_way: Mutex<OnTheWay>,
    /// The last looks that found nobody at rest.
    pub ripe: Arc<RipeLooks>,
}

impl Pieces {
    /// Gives `member`, who comes to rest, the oldest look that found nobody; whether there was one. The duty that gives
    /// looks tells the member of it.
    fn gives_look(&self, member: &Member, roster: &Roster) -> Result<bool, Refusal> {
        let free = self.ripe.free();
        if free.is_empty() || !RipeLooks::are_for(member) {
            return Ok(false);
        }
        let set = self.looks.settings();
        let mut company = self.looks.company(&set);
        Ok(company.look_at_rest(member, roster, &free)?)
    }

    /// The next piece of the member that `caller` asks for.
    fn next(
        &self,
        caller: &Caller,
        ask: PieceAsk,
    ) -> Result<Option<GivenPiece>, Refusal> {
        let asking = self.identify.asking(caller)?;
        let now = Timestamp::now();
        let store = self.store.reading();
        let roster = store.roster()?;
        let Some(member) = roster.by_session(asking.member.as_str()) else {
            return Ok(None);
        };
        if self.gives_look(member, &roster)? {
            return Ok(None);
        }
        let moves = self.moving.of(member)?;
        // Held until the piece is counted, so two members that ask at once hear of two rows.
        let mut on_the_way = self.on_the_way.lock().whole();
        let looking = Looking {
            member,
            ask,
            moves: &moves,
            on_the_way: &on_the_way,
            now,
        };
        let piece = self
            .looks
            .company(&self.looks.settings())
            .next_piece(&looking)?;
        let piece = piece.map(|piece| piece.given(member));
        if let Some(piece) = &piece {
            on_the_way.add(piece.clone(), now);
        }
        Ok(piece)
    }
}

impl Handler for Pieces {
    fn routes(&self) -> &'static [&'static str] {
        &[PieceRoute::NAME]
    }

    fn handle(&self, caller: &Caller, _: &str, ask: &RawValue) -> Reply<Box<RawValue>> {
        PieceRoute::reply(ask, |ask| self.next(caller, ask))
    }

    fn reached(&self, _: &str, answer: &RawValue) {
        let recorded = serde_json::from_str::<Option<GivenPiece>>(answer.get())
            .map_err(|error| {
                Refusal::new(format!("the named piece does not read: {error}"))
            })
            .and_then(|piece| match piece {
                Some(piece) => {
                    self.looks
                        .company(&self.looks.settings())
                        .piece_reached(&piece)?;
                    let mut on_the_way = self.on_the_way.lock().whole();
                    on_the_way.reached(&piece);
                    Ok(())
                }
                None => Ok(()),
            });
        if let Err(error) = recorded {
            tracing::warn!(%error, "co daemon: a named piece is not recorded, so its member hears of it again");
        }
    }
}
