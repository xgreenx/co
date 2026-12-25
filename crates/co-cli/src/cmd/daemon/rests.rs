//! What a member whose turn ends left with nobody, as the daemon answers it.

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

use co_core::daemon::{Caller, Handler, Reply, Route as _};
use co_core::{CompanyRoles, Home, MANAGER, Refusal, TEAM_LEAD, TaskId, Whole as _};
use co_messages::answer::Identify;
use co_messages::messages::room::Room;
use co_review::at_rest::{AtRest, GivenRest, Heard, RestRoute, Unheld};
use co_review::free::FreeRow;
use co_run::Runs;
use co_store::roster::{Member, Roster};
use co_store::store::Store;
use jiff::Timestamp;
use serde_json::value::RawValue;

use super::pressing::LiveLooks;
use crate::cmd::msg::asking::asks;

/// Tells a member whose turn ends what it left with nobody.
pub struct Rests {
    /// The company over the daemon's mailroom.
    pub looks: LiveLooks,
    /// The tasks and the roster.
    pub store: Arc<Store>,
    /// The messages and the questions.
    pub room: Arc<Room>,
    /// Whose folder of runs is the queue.
    pub home: Home,
    /// Which member asks.
    pub identify: Arc<dyn Identify>,
    /// What each member heard.
    pub said: Mutex<Heard>,
}

impl Rests {
    /// The last message of `member`, where it asks a lead or a manager something and none of those has to answer it, or
    /// wrote to the member since.
    fn unheld(&self, member: &Member, roster: &Roster) -> Result<Option<Unheld>, Refusal> {
        let session = member.session.as_str();
        let last = self
            .room
            .read(|mailroom| mailroom.traffic().sent(session).last().and_then(|id| mailroom.line(id)));
        let Some(line) = last else {
            return Ok(None);
        };
        let sent = line.message()?;
        if sent.asks_answer() || sent.meeting.is_some() || !asks(&sent.text) {
            return Ok(None);
        }
        let decides = |one: &&Member| one.role == MANAGER || CompanyRoles::position_of(&one.role) == TEAM_LEAD;
        let mut leads = sent.to.iter().filter_map(|to| roster.by_session(to)).filter(decides);
        let quiet = |lead: &&Member| {
            self.room.read(|mailroom| {
                let traffic = mailroom.traffic();
                let mut since = traffic.sent(&lead.session).filter(|id| *id > sent.id);
                !mailroom.owes(&lead.session, session) && !since.any(|id| traffic.received(session, id))
            })
        };
        let to = leads.find(quiet).map(|lead| lead.name.clone());
        Ok(to.map(|to| Unheld { id: sent.id, to }))
    }

    /// The tasks whose rows of `member` something moves on: a run of its own that waits or goes on, or an open question
    /// it asked. None where a run of its own names no task, which may be for any of them.
    fn moved(&self, member: &Member) -> Result<Option<BTreeSet<TaskId>>, Refusal> {
        let queued = Runs::home(&self.home)
            .and_then(|runs| runs.queued(&member.name))
            .map_err(|error| Refusal::new(format!("the runs do not read: {error}")))?;
        let Some(mut moved) = queued.into_iter().collect::<Option<BTreeSet<TaskId>>>() else {
            return Ok(None);
        };
        self.room.read(|mailroom| {
            let open = mailroom.questions().open().map(|open| &open.question);
            let asked = open.filter(|question| question.asker == member.session);
            moved.extend(asked.map(|question| question.about.task.clone()));
        });
        Ok(Some(moved))
    }

    /// The rows of `member` that nothing moves on.
    fn rows(&self, member: &Member, roster: &Roster) -> Result<Vec<FreeRow>, Refusal> {
        let Some(moved) = self.moved(member)? else {
            return Ok(Vec::new());
        };
        // Whoever owes it an answer to an ask since its take moves the row on.
        let asked = self.room.read(|mailroom| mailroom.awaits(&member.session));
        Ok(self.looks.company().standing_still(member, roster, &moved, asked)?)
    }

    /// What the member that `caller` asks for left with nobody and did not hear of yet.
    fn rest(&self, caller: &Caller) -> Result<Option<GivenRest>, Refusal> {
        let asking = self.identify.asking(caller)?;
        let roster = Roster::of(&**self.store.reading())?;
        let Some(member) = roster.by_session(asking.member.as_str()) else {
            return Ok(None);
        };
        let rows = self.rows(member, &roster).unwrap_or_else(|error| {
            tracing::warn!(%error, member = member.name, "what a member's rows wait for was not read");
            Vec::new()
        });
        let rest = AtRest {
            unheld: self.unheld(member, &roster)?,
            rows,
        };
        let new = self.said.lock().whole().new_to(member, rest, Timestamp::now());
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
