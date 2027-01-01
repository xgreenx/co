//! `change.yes`: the owner's approve of a change, from a terminal of their own.

use co_core::{
    Refusal,
    daemon::{
        Caller,
        Handler,
        Reply,
        Route as _,
    },
};
use co_review::owners_yes::{
    OwnersYes,
    YesRoute,
};
use co_store::roster::Callers;
use serde_json::value::RawValue;

use super::{
    own_terminal::OwnTerminal,
    pressing::LiveLooks,
};

/// Records what the owner says yes to.
pub(crate) struct OwnersYeses {
    /// The company over the daemon's store.
    pub(crate) looks: LiveLooks,
    /// Whose session runs a process: a member's program says no yes of the owner.
    pub(crate) callers: Callers,
}

impl OwnersYeses {
    fn record(&self, caller: &Caller, yes: &OwnersYes) -> Result<(), Refusal> {
        OwnTerminal::of(caller, &self.callers).map_err(|why| {
            Refusal::new(format!("{why}: run `co yes` in a terminal of your own"))
        })?;
        let set = self.looks.settings();
        yes.record(self.looks.company(&set))?;
        tracing::info!(change = %yes.change, sha = %yes.sha, "co daemon: the owner said yes to a change");
        Ok(())
    }
}

impl Handler for OwnersYeses {
    fn routes(&self) -> &'static [&'static str] {
        &[YesRoute::NAME]
    }

    fn handle(&self, caller: &Caller, _: &str, ask: &RawValue) -> Reply<Box<RawValue>> {
        YesRoute::reply(ask, |yes| self.record(caller, &yes))
    }
}
