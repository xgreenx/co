//! Which piece of work a member starts next, as the daemon answers it.

use std::sync::Arc;

use co_core::Refusal;
use co_core::daemon::{Caller, Handler, Reply, Route as _};
use co_messages::answer::Identify;
use co_review::next_piece::{GivenPiece, Looking, PieceAsk, PieceRoute};
use co_store::roster::Roster;
use co_store::store::Store;
use jiff::Timestamp;
use serde_json::value::RawValue;

use super::own_runs::OwnRuns;
use super::pressing::LiveLooks;
use crate::cmd::offer::RecentAsks as _;

/// Names members their next pieces, each written into the log of its task once the member has it.
pub struct Pieces {
    /// The company over the daemon's mailroom.
    pub looks: LiveLooks,
    /// The tasks, the decisions and the roster.
    pub store: Arc<Store>,
    /// The members' runs.
    pub runs: Arc<OwnRuns>,
    /// Which member asks.
    pub identify: Arc<dyn Identify>,
}

impl Pieces {
    /// The next piece of the member that `caller` asks for.
    fn next(&self, caller: &Caller, ask: PieceAsk) -> Result<Option<GivenPiece>, Refusal> {
        let asking = self.identify.asking(caller)?;
        let now = Timestamp::now();
        let store = self.store.reading();
        let roster = Roster::of(&**store)?;
        let Some(member) = roster.by_session(asking.member.as_str()) else {
            return Ok(None);
        };
        let asked = store
            .recent_asks(now)
            .map_err(|error| Refusal::new(format!("the owner's asks do not read: {error}")))?;
        let looking = Looking {
            member,
            ask,
            asked: &asked,
            queued: &self.runs.queued(member)?.into_iter().flatten().collect(),
            now,
        };
        let piece = self.looks.company().next_piece(&looking)?;
        Ok(piece.map(|piece| piece.given(member)))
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
            .map_err(|error| Refusal::new(format!("the named piece does not read: {error}")))
            .and_then(|piece| match piece {
                Some(piece) => Ok(self.looks.company().piece_reached(piece)?),
                None => Ok(()),
            });
        if let Err(error) = recorded {
            tracing::warn!(%error, "co daemon: a named piece is not recorded, so its member hears of it again");
        }
    }
}
