//! Which piece of work a member starts next, as the daemon answers it.

use std::collections::BTreeSet;
use std::sync::Arc;

use co_core::daemon::{Caller, Handler, Reply, Route as _};
use co_core::{Home, Refusal, TaskId};
use co_messages::answer::Identify;
use co_review::next_piece::{GivenPiece, Looking, PieceAsk, PieceRoute};
use co_run::{Runs, State};
use co_store::roster::{Member, Roster};
use co_store::store::Store;
use jiff::Timestamp;
use serde_json::value::RawValue;

use super::pressing::LiveLooks;
use crate::cmd::offer::RecentAsks as _;

/// Names members their next pieces, each written into the log of its task once the member has it.
pub struct Pieces {
    /// The company over the daemon's mailroom.
    pub looks: LiveLooks,
    /// The tasks, the decisions and the roster.
    pub store: Arc<Store>,
    /// Whose folder of runs is the queue.
    pub home: Home,
    /// Which member asks.
    pub identify: Arc<dyn Identify>,
}

impl Pieces {
    /// The tasks for which a run of `member` waits or goes on.
    fn queued(&self, member: &Member) -> Result<BTreeSet<TaskId>, Refusal> {
        let runs = Runs::home(&self.home)
            .and_then(|runs| runs.all())
            .map_err(|error| Refusal::new(format!("the runs do not read: {error}")))?;
        let stands = |state: &State| matches!(state, State::Waiting | State::AtLock | State::Running);
        let of = runs.into_iter().filter(|run| stands(&run.state));
        let of = of.map(|run| run.entry.what).filter(|what| what.owner == member.name);
        Ok(of.filter_map(|what| what.task).collect())
    }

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
            queued: &self.queued(member)?,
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
