//! Whether a member begins a new conversation now, as the daemon answers it.

use std::sync::Arc;

use co_core::{
    Build,
    ChangeName,
    Compaction,
    ConfigError,
    Home,
    Refusal,
    daemon::{
        Caller,
        Handler,
        Reply,
        Route as _,
        StoreId,
    },
};
use co_ledger::stages::Standing;
use co_messages::{
    answer::Identify,
    messages::room::Room,
};
use co_review::{
    fresh::{
        FreshAsk,
        FreshRoute,
        Over,
        Shortened,
        ShortenedRoute,
        ShortensRoute,
    },
    own_piece::{
        ActOn,
        GoesOn,
        Piece,
        Strange,
        StrangeRoute,
    },
};
use co_session::{
    context::Call,
    transcript::Transcript,
};
use co_store::{
    action::{
        Act,
        Action,
        Endings,
    },
    exchanges::Exchanges,
    roster::{
        Began,
        Change,
        Roster,
    },
    store::Store,
};
use co_watch::{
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
    /// The processes that run the members' chats.
    pub processes: ChatProcesses,
    /// Rings when a chat's next piece begins whose conversation is exchanged.
    pub next: Bell,
    /// The open requests, which tell what a branch is for.
    pub pulls: Arc<dyn OfBranch>,
}

impl Freshness {
    /// What leaves the conversation of the member that `caller` asks for to nobody. The first ask of a program that clears writes
    /// down which conversation the session runs: whoever is written down so has it exchanged.
    fn due(&self, caller: &Caller, asked: FreshAsk) -> Result<Option<Over>, Refusal> {
        let session = self.identify.asking(caller)?.member;
        let session = session.as_str();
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
            if clears {
                tracing::warn!(
                    member = member.name,
                    "a session goes on in a conversation that its start did not tell of"
                );
            }
            return Ok(None);
        }
        let have = self.looks.assignments(&roster)?;
        let Some(ahead) = have.next(session) else {
            return Ok(None);
        };
        if clears {
            // The chat changes its conversation by an exchange, which the daemon makes.
            self.next.ring();
            return Ok(None);
        }
        Ok(Over::next(ahead))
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
        let runs = self
            .identify
            .conversation(caller, &roster.after(began.clone()));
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

    /// Whether `conversation`, which the member that `caller` asks for runs, is longer than its role's may be, as
    /// [`LiveLooks::outgrown`] says. Never for any other.
    fn shortens(&self, caller: &Caller, conversation: &str) -> Result<bool, Refusal> {
        let session = self.identify.asking(caller)?.member;
        let roster = self.store.reading().roster()?;
        let running = roster.running.get(session.as_str());
        if running.is_none_or(|running| running.conversation != conversation) {
            return Ok(false);
        }
        let outgrown = self.looks.outgrown(&self.home, &roster, session.as_str())?;
        Ok(outgrown.is_some())
    }

    /// Logs what became of the shortening that the member of `caller` was asked for.
    fn shortened(&self, caller: &Caller, done: &Shortened) -> Result<(), Refusal> {
        let session = self.identify.asking(caller)?.member;
        let roster = self.store.reading().roster()?;
        let Some(member) = roster.by_session(session.as_str()) else {
            return Ok(());
        };
        let Shortened {
            conversation,
            before,
            after,
            refused,
        } = done;
        let size = self.looks.settings().build.compaction(Some(&member.role))?;
        let at = size.map(|size| size.at);
        let member = &member.name;
        if let Some(why) = refused {
            tracing::warn!(
                member,
                conversation,
                at,
                why,
                "a conversation was not shortened"
            );
        } else if after.zip(at).is_some_and(|(after, at)| after > at) {
            tracing::warn!(
                member,
                conversation,
                at,
                before,
                after,
                "a shortened conversation is still too long"
            );
        } else {
            tracing::info!(
                member,
                conversation,
                at,
                before,
                after,
                "a conversation was shortened"
            );
        }
        // An exchange may have waited for it.
        self.next.ring();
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
        let company = self.looks.company(&set);
        let to = match company.strange_to((member, &roster), &on)? {
            GoesOn::Elsewhere(to) => to,
            GoesOn::Here => return Ok(GoesOn::Here),
            GoesOn::Unknown => return Ok(GoesOn::Unknown),
        };
        // The review that a member at rest still ends gets its chat.
        let rests = roster.rest_of(&member.name).is_some();
        let stays = if rests && matches!(to, Piece::Row(_)) {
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

impl LiveLooks {
    /// The last call of the conversation that the chat of `session` runs, where that is longer than its role's may be by the
    /// settings. None for that of a review, which has room for the whole change, and for one in which nothing is left to do. One
    /// that its chat is about to leave counts too: it would come back as long, and its first turn begins before anybody asks.
    pub(crate) fn outgrown(
        &self,
        home: &Home,
        roster: &Roster,
        session: &str,
    ) -> Result<Option<Call>, Refusal> {
        let (Some(running), Some(member)) =
            (roster.running.get(session), roster.by_session(session))
        else {
            return Ok(None);
        };
        let conversation = &*running.conversation;
        let set = self.settings();
        let size = set.build.compaction(Some(&member.role))?;
        let Some(size) = size.filter(Compaction::is_by_co) else {
            return Ok(None);
        };
        let known = roster.known_to(session, conversation);
        let reviews = Action::keeper(known).is_some_and(|one| one.reviewed().is_some());
        // Whoever keeps one conversation for all work has no other one for a review.
        if reviews && Exchanges::chats(&set, roster)?.contains(session) {
            return Ok(None);
        }
        let unread =
            |error| Refusal::new(format!("the conversation did not read: {error}"));
        let id = conversation.parse().map_err(Refusal::of)?;
        let transcript =
            Transcript::of_session(&home.claude_projects(), &id).map_err(unread)?;
        let call = match transcript {
            Some(transcript) => transcript.last_call().map_err(unread)?,
            None => None,
        };
        let long = call.filter(|call| !call.is_compacted && size.is_due(call.tokens));
        match long {
            Some(call) if !self.is_done(known)? => Ok(Some(call)),
            _ => Ok(None),
        }
    }

    /// Whether nothing is left to do in a conversation that was given all of `known`, whose summary nobody would go on with: each is
    /// over, or is the work on a row that waits for its merge alone.
    fn is_done(&self, known: &[Action]) -> Result<bool, Refusal> {
        let mut endings = Endings::of(self.reading());
        let mut open = Vec::new();
        for action in known {
            if !endings.is_over(action).map_err(Refusal::of)? {
                open.push(action);
            }
        }
        if open.is_empty() {
            return Ok(!known.is_empty());
        }
        let stages = self.stages();
        Ok(open.iter().all(|action| match &action.act {
            Act::Work(row) => stages
                .as_ref()
                .and_then(|stages| stages.rows.get(row))
                .is_some_and(Standing::awaits_merge),
            _ => false,
        }))
    }
}

impl Handler for Freshness {
    fn routes(&self) -> &'static [&'static str] {
        &[
            FreshRoute::NAME,
            ActionRoute::NAME,
            BehindRoute::NAME,
            StrangeRoute::NAME,
            ShortensRoute::NAME,
            ShortenedRoute::NAME,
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
            ShortensRoute::NAME => {
                ShortensRoute::reply(ask, |of: String| self.shortens(caller, &of))
            }
            ShortenedRoute::NAME => {
                ShortenedRoute::reply(ask, |done| self.shortened(caller, &done))
            }
            _ => FreshRoute::reply(ask, |ask| self.due(caller, ask)),
        }
    }
}
