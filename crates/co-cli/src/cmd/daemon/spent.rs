//! What the tasks used, as the weekly budget's duty reads it: the daemon's own tally over the board and the staff.

use std::sync::Arc;

use co_core::{Refusal, StaffLimits};
use co_staff::staff::Standings;
use co_store::board::Board;
use co_usage::{Ask, Document, Tally};
use co_watch::pace::Spending;
use jiff::Timestamp;
use jiff::civil::Date;

/// The daemon's tally, with the members it counts.
pub struct TallySpending {
    /// The tally.
    pub tally: Arc<Tally>,
    /// The standing members, over the store the tasks are read from.
    pub standings: Standings,
    /// What the members never take.
    pub limits: StaffLimits,
}

impl Spending for TallySpending {
    fn since(&self, since: Date, now: Timestamp) -> Result<Document, Refusal> {
        let board = Board::of(&self.standings.store, &self.limits).map_err(|e| Refusal::new(e.to_string()))?;
        let staff = self.standings.list().map_err(|e| Refusal::new(e.to_string()))?;
        let ask = Ask {
            tasks: board.tasks,
            staff: Some(staff.staff),
            since: Some(since),
        };
        Ok(self.tally.answer(&ask, now))
    }
}
