//! What a member whose turn ends left with nobody, as the daemon answers it.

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
use co_messages::{
    answer::Identify,
    messages::room::Room,
};
use co_review::at_rest::{
    GivenRest,
    Heard,
    RestRoute,
};
use co_store::store::Store;
use jiff::Timestamp;
use serde_json::value::RawValue;

use super::{
    moving::Moving,
    pressing::LiveLooks,
};

/// Tells a member whose turn ends what it left with nobody.
pub struct Rests {
    /// The company over the daemon's mailroom.
    pub looks: LiveLooks,
    /// The tasks and the roster.
    pub store: Arc<Store>,
    /// The messages and the questions.
    pub room: Arc<Room>,
    /// What moves the members' rows on.
    pub moving: Moving,
    /// Which member asks.
    pub identify: Arc<dyn Identify>,
    /// What each member heard.
    pub said: Mutex<Heard>,
}

impl Rests {
    /// What the member that `caller` asks for left with nobody and did not hear of yet.
    fn rest(&self, caller: &Caller) -> Result<Option<GivenRest>, Refusal> {
        let asking = self.identify.asking(caller)?;
        let roster = self.store.reading().roster()?;
        let Some(member) = roster.by_session(asking.member.as_str()) else {
            return Ok(None);
        };
        let set = self.looks.settings();
        let still = |moves| {
            Ok::<_, Refusal>(
                self.looks
                    .company(&set)
                    .standing_still(member, &roster, &moves)?,
            )
        };
        let rows = self.moving.of(member).and_then(still).unwrap_or_else(|error| {
            tracing::warn!(%error, member = member.name, "what a member's rows wait for was not read");
            Vec::new()
        });
        let rest = self.looks.company(&set).left_by(member, &roster, rows)?;
        let new = self
            .said
            .lock()
            .whole()
            .new_to(member, rest, Timestamp::now());
        Ok(new.given(member))
    }
}

impl Handler for Rests {
    fn routes(&self) -> &'static [&'static str] {
        &[RestRoute::NAME]
    }

    fn handle(&self, caller: &Caller, _: &str, ask: &RawValue) -> Reply<Box<RawValue>> {
        RestRoute::reply(ask, |()| self.rest(caller))
    }

    fn reached(&self, _: &str, answer: &RawValue) {
        match serde_json::from_str::<Option<GivenRest>>(answer.get()) {
            Ok(Some(given)) => self.said.lock().whole().reached(given, Timestamp::now()),
            Ok(None) => {}
            Err(error) => {
                tracing::warn!(%error, "co daemon: what a member left does not read, so it hears of it again")
            }
        }
    }
}
