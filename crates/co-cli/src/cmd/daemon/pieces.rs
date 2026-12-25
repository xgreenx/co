//! Which piece of work a member starts next, as the daemon answers it.

use std::collections::BTreeSet;
use std::sync::Arc;

use co_core::{Home, Refusal, TaskId};

use co_messages::answer::{Answer, Asking};
use co_review::next_piece::{Looking, PieceAsk, PieceRoute};
use co_run::Runs;
use co_store::roster::{Member, Roster};
use co_store::store::Store;
use jiff::Timestamp;

use super::pressing::LiveLooks;
use crate::cmd::offer::RecentAsks as _;

/// Names members their next pieces, each written into the log of its task first.
pub struct Pieces {
    /// The company over the daemon's mailroom.
    pub looks: LiveLooks,
    /// The tasks, the decisions and the roster.
    pub store: Arc<Store>,
    /// Whose folder of runs is the queue.
    pub home: Home,
}

impl Pieces {
    /// The tasks for which a run of `member` waits or goes on.
    fn queued(&self, member: &Member) -> Result<BTreeSet<TaskId>, Refusal> {
        let queued = Runs::home(&self.home)
            .and_then(|runs| runs.queued(&member.name))
            .map_err(|error| Refusal::new(format!("the runs do not read: {error}")))?;
        Ok(queued.into_iter().flatten().collect())
    }
}

impl Answer<PieceRoute> for Pieces {
    fn answer(&self, asking: &Asking, ask: PieceAsk) -> Result<Option<String>, Refusal> {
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
        Ok(piece.map(|piece| piece.to_string()))
    }
}
