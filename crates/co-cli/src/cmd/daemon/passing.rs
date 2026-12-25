//! A free row that a member heard of and did not take goes to the next one as that member's turn is over.

use std::sync::Arc;

use co_core::Refusal;
use co_core::daemon::{Caller, Handler, Reply, Route as _};
use co_messages::answer::Identify;
use co_messages::msg::notices::WatcherSends;
use co_review::passed_on::OverRoute;
use co_store::roster::Roster;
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
