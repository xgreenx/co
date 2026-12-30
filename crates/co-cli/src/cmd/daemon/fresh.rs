//! Whether a member begins a new conversation now, as the daemon answers it.

use std::sync::Arc;

use co_core::{
    Home,
    Refusal,
    TEAM_LEAD,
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
use co_review::{
    fresh::{
        Due,
        FreshAsk,
        FreshRoute,
        Over,
    },
    fresh_reviews::{
        FreshRest,
        FreshReviews,
        LastCall,
    },
};
use co_session::{
    session::SessionId,
    transcript::Transcript,
};
use co_store::{
    roster::{
        Began,
        Change,
    },
    store::Store,
};
use co_watch::pace::Budget;
use jiff::Timestamp;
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
    /// The home with the transcripts and the accounts' file.
    pub home: Home,
}

impl Freshness {
    /// The last call of the model in `conversation`; none before the first, or where its transcript does not read.
    fn last_call(&self, conversation: &str, budget: &Budget) -> Option<LastCall> {
        let id: SessionId = conversation.parse().ok()?;
        let found = Transcript::of_session(&self.home.claude_projects(), &id)
            .and_then(|found| found.map_or(Ok(None), |found| found.last_call()));
        let call = found
            .inspect_err(|error| tracing::warn!(%error, conversation, "co daemon: the last call of a conversation was not read"))
            .ok()
            .flatten()?;
        let at = call.at?;
        let limited = budget.limited_since(&self.home, at);
        Some(LastCall {
            tokens: call.tokens,
            at,
            limited: limited
                .inspect_err(|error| tracing::warn!(%error, "co daemon: whether an account reached its limit was not read"))
                .unwrap_or_default(),
        })
    }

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
        let left_open = self.room.read(|mailroom| mailroom.left_open(session));
        // A review under way that keeps the memory of the others says nothing of a conversation at rest.
        let ended = company
            .due_fresh(&roster, Some(session))?
            .remove(session)
            .and_then(|due| due.leaving(left_open.clone()));
        let due = match ended {
            Some(due) => Some(due),
            None => {
                let rule = FreshReviews::of(company.build)?;
                let (rest, leads) =
                    rule.map_or((None, None), |rule| (rule.rest, rule.leads));
                let budget = Budget::of(company.build)?;
                let last = || self.last_call(&conversation, &budget);
                if member.role == TEAM_LEAD {
                    let done = || self.room.read(|mailroom| mailroom.has_done(session));
                    leads
                        .filter(|_| done())
                        .and_then(|rule| rule.due(member, running.since, last()?))
                } else {
                    let now = self.store.reading().now();
                    let rests = |rule: &FreshRest| {
                        let since =
                            now.checked_sub(rule.cached).unwrap_or(Timestamp::MIN);
                        self.room
                            .read(|mailroom| mailroom.at_rest(session, since.into()))
                    };
                    let cold =
                        rest.filter(rests).and_then(|rule| rule.cold(last()?, now));
                    cold.map(|cold| company.due_at_rest(&roster, session, cold))
                        .transpose()?
                        .flatten()
                }
            }
        };
        let Some(mut due) = due.and_then(|due| due.leaving(left_open)) else {
            return Ok(None);
        };
        if !matches!(due.over, Over::Rested(_) | Over::Long(_)) || due.summed.is_some() {
            let since = due.unsaid_since();
            due.read = self
                .room
                .read(|mailroom| mailroom.inbox(session).read_since(since));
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
