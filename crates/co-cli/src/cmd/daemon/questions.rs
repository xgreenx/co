//! The questions that wait at a research nobody works on, and the member that takes one on in the conversation its chat runs.

use std::{
    collections::BTreeSet,
    sync::Arc,
};

use co_core::{
    Build,
    CompanyRoles,
    Home,
    Refusal,
    daemon::{
        Caller,
        Handler,
        Reply,
        Route,
        StoreId,
    },
};
use co_messages::answer::Identify;
use co_store::{
    action::Action,
    exchanges::Exchanges,
    roster::{
        Member,
        Roster,
    },
    store::Store,
};
use co_watch::{
    calls::CallBoard,
    conversations::Conversations,
    next::WaitingQuestions,
};
use serde_json::value::RawValue;

use super::pressing::LiveLooks;

/// `research.take`: the caller answers the questions at a research in the conversation that it asks from.
pub struct TakeResearchRoute;

impl Route for TakeResearchRoute {
    const NAME: &'static str = "research.take";
    type Ask = Action;
    type Answer = ();
}

/// Tells them, and gives them to who asks.
pub struct Questions {
    /// The company over the daemon's mailroom.
    pub looks: LiveLooks,
    /// The review seats, which tell who has a review.
    pub board: CallBoard,
    /// The staff log.
    pub store: Arc<Store>,
    /// Which member asks.
    pub identify: Arc<dyn Identify>,
    /// The home and the name of the store, below which the chats' exchanges stand.
    pub exchanges: (Home, StoreId),
    /// The settings that say where.
    pub build: Build,
}

impl Questions {
    /// The researches that chats are on their way to.
    fn going(&self) -> Result<BTreeSet<Action>, Refusal> {
        let (home, id) = &self.exchanges;
        let conversations =
            Conversations::of(home, id, &self.build).map_err(Refusal::of)?;
        conversations.going()
    }

    /// Whether `member` can answer a question of its role now: it has no other work, and its chat changes its conversation.
    fn is_free(&self, member: &Member, roster: &Roster) -> Result<bool, Refusal> {
        let session = &member.session;
        let chats =
            Exchanges::chats(&self.looks.settings(), roster).map_err(Refusal::of)?;
        Ok(roster.rest_of(&member.name).is_none()
            && !roster.lent.contains_key(session)
            && chats.contains(session)
            && self.looks.free(&self.board, roster)?.contains(session))
    }

    /// Has the chat that `caller` asks from answer the questions at `research`.
    fn takes(&self, caller: &Caller, research: &Action) -> Result<(), Refusal> {
        let asking = self.identify.asking(caller)?;
        let session = asking.member.as_str();
        let roster = self.store.reading().roster()?;
        let member = roster
            .by_session(session)
            .ok_or_else(|| Refusal::new("the caller is no member of the staff"))?;
        let role = CompanyRoles::position_of(&member.role);
        if research.role.as_str() != role {
            return Err(Refusal::new(format!(
                "{research} is for another role than yours, {role}"
            )));
        }
        // Another conversation of the member's, as one that a command started, reads none of its messages.
        let asks = self.identify.conversation(caller, &roster);
        let runs = roster.running.get(session).map(|one| &one.conversation);
        let Some(conversation) = asks.filter(|asks| Some(asks) == runs) else {
            return Err(Refusal::new(
                "this is not known to be the conversation that your chat runs, so its messages would not come here",
            ));
        };
        if roster.answers(session).any(|one| one == research) {
            return Ok(());
        }
        let waiting = self.looks.unrun_research();
        let Some(asked) = waiting.iter().find(|one| one.action == *research) else {
            return Err(Refusal::new(format!(
                "no question waits at {research}, or somebody works on it"
            )));
        };
        if !self.looks.may_answer(asked, session, &roster)? {
            return Err(Refusal::new(format!(
                "you ask at {research} yourself: another member of your role answers there"
            )));
        }
        if !self.is_free(member, &roster)? {
            return Err(Refusal::new(format!(
                "you have other work, or your chat keeps its conversation: {research} waits for a free member"
            )));
        }
        let set = self.looks.settings();
        let mut company = self.looks.company(&set);
        company.store = &self.store;
        let goes = || Ok(self.going()?.contains(research));
        Ok(company.answers_beside((session, &conversation), research, goes)?)
    }
}

impl WaitingQuestions for Questions {
    fn unanswered(&self, session: &str) -> Result<Vec<Action>, Refusal> {
        let roster = self.store.reading().roster()?;
        let Some(member) = roster.by_session(session) else {
            return Ok(Vec::new());
        };
        let role = CompanyRoles::position_of(&member.role);
        let mut waiting = Vec::new();
        for one in self.looks.unrun_research() {
            if one.action.role.as_str() == role
                && self.looks.may_answer(&one, session, &roster)?
            {
                waiting.push(one.action);
            }
        }
        if waiting.is_empty() || !self.is_free(member, &roster)? {
            return Ok(Vec::new());
        }
        let going = self.going()?;
        waiting.retain(|action| !going.contains(action));
        Ok(waiting)
    }
}

impl Handler for Questions {
    fn routes(&self) -> &'static [&'static str] {
        &[TakeResearchRoute::NAME]
    }

    fn handle(&self, caller: &Caller, _: &str, ask: &RawValue) -> Reply<Box<RawValue>> {
        TakeResearchRoute::reply(ask, |research| self.takes(caller, &research))
    }
}
