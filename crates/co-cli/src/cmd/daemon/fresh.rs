//! Whether a member begins a new conversation now, as the daemon answers it.

use std::{
    path::PathBuf,
    sync::Arc,
};

use co_core::{
    Refusal,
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
use co_review::fresh::{
    Due,
    FreshAsk,
    FreshRoute,
};
use co_store::{
    roster::{
        Began,
        Change,
    },
    store::Store,
};
use serde_json::value::RawValue;

use super::pressing::LiveLooks;

/// Tells a member that nothing needs the memory of its conversation any more.
pub struct Freshness {
    /// The company over the daemon's mailroom.
    pub looks: LiveLooks,
    /// The daemon's mailroom.
    pub room: Arc<Room>,
    /// The tasks and the staff log.
    pub store: Arc<Store>,
    /// Which member asks.
    pub identify: Arc<dyn Identify>,
    /// The folder that holds the members' folders.
    pub work: PathBuf,
}

impl Freshness {
    /// What leaves the conversation of the member that `caller` asks for to nobody. The first ask of a
    /// program that clears writes down which conversation the session runs: what the member ends from then on counts.
    fn due(&self, caller: &Caller, asked: FreshAsk) -> Result<Option<Due>, Refusal> {
        let session = self.identify.asking(caller)?.member;
        let session = session.as_str();
        let set = self.looks.settings();
        let company = self.looks.company(&set);
        let roster = self.store.reading().roster()?;
        let served = &company.config.routing.fresh_start;
        let Some(member) = roster
            .by_session(session)
            .filter(|member| served.serves(&member.name, &member.role))
        else {
            return Ok(None);
        };
        let FreshAsk {
            conversation,
            clears,
        } = asked;
        let Some(running) = roster.running.get(session) else {
            if clears {
                let began = Began {
                    at: self.store.reading().now().into(),
                    session: session.to_owned(),
                    conversation,
                    empty: false,
                };
                self.store.write(|write| {
                    write.add_rows(&[Change::Began(began.clone())], "began")
                })?;
            }
            return Ok(None);
        };
        if running.conversation != conversation {
            // Nobody wrote down that this one began: a clear would come again at each turn's end.
            if clears {
                tracing::warn!(
                    member = member.name,
                    "a session goes on in a conversation that its start did not tell of"
                );
            }
            return Ok(None);
        }
        let Some(due) = company.due_fresh(&roster, &self.work)?.remove(session) else {
            return Ok(None);
        };
        let left_open = self.room.read(|mailroom| mailroom.left_open(session));
        let Some(mut due) = due.leaving(left_open) else {
            return Ok(None);
        };
        if let Some(written) = due.note.written() {
            due.read = self
                .room
                .read(|mailroom| mailroom.inbox(session).read_since(written.into()));
        }
        Ok(Some(due))
    }
}

impl Handler for Freshness {
    fn routes(&self) -> &'static [&'static str] {
        &[FreshRoute::NAME]
    }

    fn handle(&self, caller: &Caller, _: &str, ask: &RawValue) -> Reply<Box<RawValue>> {
        FreshRoute::reply(ask, |ask| self.due(caller, ask))
    }
}
