//! What a member's conversation was given.

use co_core::{
    MANAGER,
    Refusal,
    TEAM_LEAD,
};
use co_store::{
    action::Action,
    roster::{
        Change,
        Holds,
        Roster,
    },
};

use crate::company::{
    Company,
    CompanyError,
};

impl Company<'_> {
    /// Writes down, by the daemon's word, that the chat of `session` answers the questions at `research` in its `conversation`,
    /// beside what that knows and the researches that it answers already. Refused where another chat does by now.
    pub fn answers_beside(
        &self,
        (session, conversation): (&str, &str),
        research: &Action,
    ) -> Result<(), CompanyError> {
        self.store.write(|write| {
            let roster: Roster = Roster::of(write)?;
            let mut members = roster.members().iter();
            if let Some(other) = members.find(|member| {
                member.session != session
                    && roster.rest_of(&member.name).is_none()
                    && roster.answers(&member.session).any(|one| one == research)
            }) {
                let why = format!("{} works on {research}", other.name);
                return Err(Refusal::new(why).into());
            }
            let mut given: Vec<Action> = roster.answers(session).cloned().collect();
            if given.contains(research) {
                return Ok(());
            }
            given.push(research.clone());
            let mut actions = Vec::new();
            for action in roster.known_to(session, conversation) {
                if action != research && !action.is_anothers(write, session)? {
                    actions.push(action.clone());
                }
            }
            actions.push(research.clone());
            let holds = Change::Holds(Holds {
                at: write.now().into(),
                session: session.to_owned(),
                conversation: conversation.to_owned(),
                actions,
                begun: true,
                given,
            });
            Ok(write.add_rows(&[holds], "holds")?)
        })
    }

    /// Writes down that the caller's `conversation` was given `actions` beside what it knows; nothing where it was
    /// given them all last. A row that another member took since is left out: theirs counts for it. A team lead and the manager
    /// keep one conversation for all they do, so nothing is written of them.
    pub fn given_to(
        &self,
        conversation: &str,
        actions: impl IntoIterator<Item = Action>,
    ) -> Result<(), CompanyError> {
        let session = &self.session.id;
        let mut given: Vec<Action> = Vec::new();
        for action in actions {
            if !given.contains(&action) {
                given.push(action);
            }
        }
        self.store.write(|write| {
            let roster: Roster = Roster::of(write)?;
            let keeps_one = |role: &str| [MANAGER, TEAM_LEAD].contains(&role);
            let member = roster.by_session(session);
            if member.is_none_or(|member| keeps_one(&member.role)) {
                return Ok(());
            }
            let chat = (session.as_str(), conversation);
            if given
                .iter()
                .all(|action| roster.was_given_last(action, chat))
            {
                return Ok(());
            }
            let mut actions: Vec<Action> = Vec::new();
            for action in roster.known_to(session, conversation) {
                if !action.is_anothers(write, session)? {
                    actions.push(action.clone());
                }
            }
            for action in &given {
                if !actions.contains(action) {
                    actions.push(action.clone());
                }
            }
            let holds = Change::Holds(Holds {
                at: write.now().into(),
                session: session.clone(),
                conversation: conversation.to_owned(),
                actions,
                begun: false,
                given: given.clone(),
            });
            Ok::<_, CompanyError>(write.add_rows(&[holds], "holds")?)
        })
    }
}
