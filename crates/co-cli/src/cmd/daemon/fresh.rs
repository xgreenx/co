//! Whether a member begins a new conversation now, as the daemon answers it.

use std::sync::Arc;

use co_core::{
    Build,
    ChangeName,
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
use co_review::{
    fresh::{
        Due,
        FreshAsk,
        FreshRoute,
        Over,
    },
    own_piece::{
        ActOn,
        GoesOn,
        Strange,
        StrangeRoute,
    },
};
use co_store::{
    action::Endings,
    exchanges::Exchanges,
    fresh_reviews::FreshReviews,
    roster::{
        Began,
        Change,
        Roster,
    },
    store::Store,
};
use co_watch::{
    calls::CallBoard,
    conversations::{
        ActionRoute,
        Conversations,
        HeldAction,
        Which,
    },
    crowded::OfBranch,
    duty::news::Bell,
};
use serde_json::value::RawValue;

use super::{
    exchanging::ChatProcesses,
    pressing::{
        GoesOnWith,
        LiveLooks,
    },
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
    /// The open requests, which tell what a branch is for.
    pub pulls: Arc<dyn OfBranch>,
}

impl Freshness {
    /// What leaves the conversation of the member that `caller` asks for to nobody. The first ask of a program that clears writes
    /// down which conversation the session runs: whoever is written down so has it exchanged, or ended where it leads.
    fn due(&self, caller: &Caller, asked: FreshAsk) -> Result<Option<Due>, Refusal> {
        let session = self.identify.asking(caller)?.member;
        let session = session.as_str();
        let set = self.looks.settings();
        let company = self.looks.company(&set);
        let roster = self.store.reading().roster()?;
        let Some(member) = roster.by_session(session) else {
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
        let ahead = self.looks.ahead(&self.board, &roster, Some(session))?;
        let left_open = || self.room.read(|mailroom| mailroom.left_open(session));
        if let Some(ahead) = ahead.into_values().next() {
            // One at rest goes on with its next row once its rest ended.
            let is_row = matches!(ahead, GoesOnWith::Row(_));
            if is_row && roster.rest_of(&member.name).is_some() {
                return Ok(None);
            }
            if clears {
                // The chat keeps the name of its conversation: a clear would give it another.
                self.next.ring();
                return Ok(None);
            }
            return Ok(Due::from(Over::from(ahead)).leaving(left_open()));
        }
        let leads = FreshReviews::of(company.build)?.and_then(|rule| rule.leads);
        let done = || self.room.read(|mailroom| mailroom.has_done(session));
        let Some(rule) = leads.filter(|_| member.role == TEAM_LEAD && done()) else {
            return Ok(None);
        };
        let last = self.conversations(company.build)?.last_call(&conversation);
        let due = last.and_then(|last| Due::of_lead(rule, member, running.since, last));
        Ok(due.and_then(|due| due.leaving(left_open())))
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

    /// The piece that the act of `caller` on `on` is of, where its chat works on another one, with what keeps the chat from it.
    fn strange(
        &self,
        caller: &Caller,
        mut on: ActOn,
    ) -> Result<GoesOn<Strange>, Refusal> {
        let session = self.identify.asking(caller)?.member;
        let session = session.as_str();
        let set = self.looks.settings();
        let roster = self.store.reading().roster()?;
        let Some(member) = roster.by_session(session) else {
            return Ok(GoesOn::Here);
        };
        let Some(running) = roster.running.get(session) else {
            // The staff log may yet tell its conversation, and with it whether the chat is exchanged.
            let rule = Exchanges::of(&set.build)?;
            return Ok(match rule.is_some_and(|rule| rule.may_keep(member)) {
                true => GoesOn::Unknown,
                false => GoesOn::Here,
            });
        };
        // A chat that nobody exchanges does all that its member has.
        if !Exchanges::chats(&set, &roster)?.contains(session) {
            return Ok(GoesOn::Here);
        }
        // Another conversation of the member's, as one that a command started, was given nothing.
        let asks = self.identify.conversation(caller, &roster);
        if asks.as_ref() != Some(&running.conversation) {
            return Ok(GoesOn::Unknown);
        }
        let now = self.store.reading().now();
        for (repo, branch) in &on.branches {
            let request = self.pulls.on_branch((repo, branch), now)?;
            on.changes.extend(request.map(ChangeName::from));
        }
        let has_seat = |change: &ChangeName| {
            let followed = self.board.seats(change);
            followed.is_some_and(|one| {
                let mut seats = one.seats.iter();
                seats.any(|seat| seat.to.as_deref() == Some(session))
            })
        };
        let company = self.looks.company(&set);
        let to = match company.strange_to((member, &roster), &on, has_seat)? {
            GoesOn::Elsewhere(to) => to,
            GoesOn::Here => return Ok(GoesOn::Here),
            GoesOn::Unknown => return Ok(GoesOn::Unknown),
        };
        let stays = if roster.rest_of(&member.name).is_some() {
            Some("a member at rest keeps its chat")
        } else if self
            .conversations(company.build)?
            .is_under_way(&roster, session)?
        {
            Some("the exchange of this chat began and does not end")
        } else if self.processes.behind(session)?.is_none() {
            Some("a process of this chat does not say what it runs, which keeps the chat")
        } else {
            None
        };
        Ok(GoesOn::Elsewhere(Strange {
            to,
            does: on.does,
            stays: stays.map(str::to_owned),
        }))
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
        &[
            FreshRoute::NAME,
            ActionRoute::NAME,
            BehindRoute::NAME,
            StrangeRoute::NAME,
        ]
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
            StrangeRoute::NAME => StrangeRoute::reply(ask, |on| self.strange(caller, on)),
            _ => FreshRoute::reply(ask, |ask| self.due(caller, ask)),
        }
    }
}
