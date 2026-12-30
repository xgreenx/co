//! Whether a member begins a new conversation now, as the daemon answers it.

use std::sync::Arc;

use co_core::{
    Build,
    ConfigError,
    Home,
    Refusal,
    TEAM_LEAD,
    daemon::{
        Caller,
        Handler,
        Reply,
        Route as _,
        StoreId,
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
    Over,
    TookSeat,
};
use co_store::{
    action::Endings,
    exchanges::Exchanges,
    fresh_reviews::{
        FreshRest,
        FreshReviews,
    },
    roster::{
        Began,
        Change,
        Roster,
    },
    store::Store,
};
use co_watch::{
    calls::{
        CallBoard,
        SeatMove,
    },
    conversations::{
        ActionRoute,
        Conversations,
        HeldAction,
        Which,
    },
    duty::news::Bell,
};
use jiff::Timestamp;
use serde_json::value::RawValue;

use super::{
    exchanging::ChatProcesses,
    pressing::LiveLooks,
};
use crate::cmd::hook::longrun::{
    BehindRoute,
    KeepsChat,
};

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
    /// The store's id, which names the folder of the conversations that no chat holds.
    pub id: StoreId,
    /// The review seats, which tell whose chat goes on with a review in the conversation of that review.
    pub board: CallBoard,
    /// The processes that run the members' chats.
    pub processes: ChatProcesses,
    /// Rings when a chat's next piece begins whose conversation is exchanged.
    pub next: Bell,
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
                self.begins(caller, &roster, began)?;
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
        let ended = company.due_fresh(&roster, Some(session))?.remove(session);
        let row_first = ended
            .as_ref()
            .is_some_and(|due| due.over.is_before_reviews());
        // The chat keeps the name of its conversation, so nothing is cleared.
        if !row_first
            && let Some(took) = self.board.moving(&set, &roster)?.remove(session)
        {
            if clears {
                self.next.ring();
                return Ok(None);
            }
            let SeatMove { change, at, .. } = took;
            return Ok(Some(TookSeat { change, at }.into()));
        }
        let left_open = self.room.read(|mailroom| mailroom.left_open(session));
        // A review under way that keeps the memory of the others says nothing of a conversation at rest.
        let ended = ended.and_then(|due| due.leaving(left_open.clone()));
        let due = match ended {
            Some(due) => Some(due),
            None => {
                let rule = FreshReviews::of(company.build)?;
                let (rest, leads) =
                    rule.map_or((None, None), |rule| (rule.rest, rule.leads));
                let conversations = self.conversations(company.build)?;
                let last = || conversations.last_call(&conversation);
                if member.role == TEAM_LEAD {
                    let done = || self.room.read(|mailroom| mailroom.has_done(session));
                    leads.filter(|_| done()).and_then(|rule| {
                        Due::of_lead(rule, member, running.since, last()?)
                    })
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
        // One at rest goes on with its next piece, and is asked how far its rows are, once its rest ended.
        if (due.moves() || !due.is_summed()) && roster.rest_of(&member.name).is_some() {
            return Ok(None);
        }
        if clears && due.clears() && matches!(due.over, Over::Took(_)) {
            let exchanges = Exchanges::of(company.build)?;
            if exchanges.is_some_and(|set| set.serves(member)) {
                // The chat keeps the name of its conversation: a clear would give it another.
                self.next.ring();
                return Ok(None);
            }
        }
        if !matches!(due.over, Over::Rested(_) | Over::Long(_)) || due.summed.is_some() {
            let since = due.unsaid_since();
            due.read = self
                .room
                .read(|mailroom| mailroom.inbox(session).read_since(since));
        }
        Ok(Some(due))
    }
}

impl Freshness {
    /// Writes down that the session of `caller` runs the conversation of `began`, where its processes say so too: whoever is
    /// written down for a conversation has it exchanged.
    fn begins(
        &self,
        caller: &Caller,
        roster: &Roster,
        began: Began,
    ) -> Result<(), Refusal> {
        let runs = self.identify.conversation(caller, &roster.after(&began));
        if runs.as_ref() != Some(&began.conversation) {
            tracing::warn!(
                session = began.session,
                conversation = began.conversation,
                "a member names a conversation that its processes do not run: it is not written down"
            );
            return Ok(());
        }
        self.store
            .write(|write| write.add_rows(&[Change::Began(began.clone())], "began"))?;
        Ok(())
    }

    /// What runs in the background of the chat of `caller` and keeps it from its next piece, or wakes it at rest.
    fn behind(&self, caller: &Caller) -> Result<KeepsChat, Refusal> {
        let session = self.identify.asking(caller)?.member;
        let roster = self.store.reading().roster()?;
        let chats = Exchanges::chats(&self.looks.settings(), &roster)?;
        let member = roster.by_session(session.as_str());
        let rests = member.is_some_and(|member| roster.rest_of(&member.name).is_some());
        let behind = match rests || chats.contains(session.as_str()) {
            true => self.processes.behind(session.as_str())?,
            false => None,
        };
        Ok(KeepsChat {
            commands: behind.unwrap_or_default(),
            rests,
        })
    }

    /// What is known of the actions that `caller` asks for.
    fn held(&self, caller: &Caller, asked: Which) -> Result<Vec<HeldAction>, Refusal> {
        let session = self.identify.asking(caller)?.member;
        let set = self.looks.settings();
        let store = self.store.reading();
        let roster = store.roster()?;
        let conversations = self.conversations(&set.build)?;
        let mut endings = Endings::of(store);
        let actions = match asked {
            Which::Open => return Ok(conversations.open(store, &roster)?),
            Which::Own(conversation) => {
                roster.known_to(session.as_str(), &conversation).to_vec()
            }
            Which::Named(named) => named.all(&mut endings, &roster)?,
        };
        let held = actions
            .iter()
            .map(|action| conversations.held(&roster, &mut endings, action));
        Ok(held.collect::<Result<_, _>>()?)
    }

    fn conversations(&self, build: &Build) -> Result<Conversations, ConfigError> {
        Conversations::of(&self.home, &self.id, build)
    }
}

impl Handler for Freshness {
    fn routes(&self) -> &'static [&'static str] {
        &[FreshRoute::NAME, ActionRoute::NAME, BehindRoute::NAME]
    }

    fn handle(
        &self,
        caller: &Caller,
        route: &str,
        ask: &RawValue,
    ) -> Reply<Box<RawValue>> {
        match route {
            ActionRoute::NAME => ActionRoute::reply(ask, |ask| self.held(caller, ask)),
            BehindRoute::NAME => BehindRoute::reply(ask, |()| self.behind(caller)),
            _ => FreshRoute::reply(ask, |ask| self.due(caller, ask)),
        }
    }
}
