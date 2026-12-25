//! A free row that a member heard of and did not take goes to the next one: as that member's turn is over, or minutes
//! after it heard.

use std::sync::Arc;
use std::time::Duration;

use co_core::Refusal;
use co_core::daemon::{Caller, Handler, Reply, Route as _};
use co_messages::answer::Identify;
use co_messages::msg::notices::WatcherSends;
use co_review::next_piece::OFFERED;
use co_review::passed_on::OverRoute;
use co_store::roster::Roster;
use co_watch::duty::{Duty, Tell};
use jiff::Timestamp;
use serde_json::value::RawValue;

use crate::cmd::offer::LiveOffers;

/// Passes on the rows a member leaves free.
pub struct Passing {
    /// Who hears of a free row.
    pub offers: LiveOffers,
    /// The watcher's messages.
    pub sends: WatcherSends,
    /// Whose turn is over.
    pub identify: Arc<dyn Identify>,
}

impl Passing {
    /// Offers the next members what the member that `caller` asks for left free.
    fn over(&self, caller: &Caller) -> Result<(), Refusal> {
        let asking = self.identify.asking(caller)?;
        let roster = Roster::of(&**self.offers.store.reading())?;
        let Some(member) = roster.by_session(asking.member.as_str()) else {
            return Ok(());
        };
        for tell in self.offers.pass_on(member, &roster)? {
            self.sends.send(&tell.address, &tell.text, tell.notice, tell.wake)?;
        }
        Ok(())
    }
}

impl Handler for Passing {
    fn routes(&self) -> &'static [&'static str] {
        &[OverRoute::NAME]
    }

    fn handle(&self, caller: &Caller, _: &str, ask: &RawValue) -> Reply<Box<RawValue>> {
        OverRoute::reply(ask, |()| self.over(caller))
    }
}

/// The duty that passes on the rows whose last hearer took none of them in the [`OFFERED`] after it heard: one at work on
/// its own row, or whose wake failed, ends no turn that would.
pub struct Overdue {
    /// Who hears of a free row.
    pub offers: LiveOffers,
    /// When the next rows come up, as the last pass saw them.
    pub next: Option<Timestamp>,
}

impl Duty for Overdue {
    const NAME: &'static str = "overdue";
    type Told = ();
    type Error = Refusal;

    /// No offer comes up unseen: one made after a pass is due [`OFFERED`] later, when the next pass has run.
    fn every(&self, now: Timestamp) -> Duration {
        let next = self.next.map_or(OFFERED, |next| next.duration_since(now).min(OFFERED));
        next.try_into().unwrap_or_default()
    }

    fn pass(&mut self, (): &mut (), now: Timestamp) -> Result<Vec<Tell>, Refusal> {
        // A pass that fails names no moment, or the next one would run at once.
        self.next = None;
        let (tells, next) = self.offers.overdue(now)?;
        self.next = next;
        Ok(tells)
    }
}
