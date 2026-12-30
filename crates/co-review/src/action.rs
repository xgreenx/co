//! What a member's conversation was given.

use co_core::{
    MANAGER,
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
    /// Writes down that the caller's `conversation` was given `actions` beside what it knows; nothing where it knows them
    /// all. A team lead and the manager keep one conversation for all they do, so nothing is written of them.
    pub fn given_to(
        &self,
        conversation: &str,
        actions: impl IntoIterator<Item = Action>,
    ) -> Result<(), CompanyError> {
        let session = &self.session.id;
        let given: Vec<Action> = actions.into_iter().collect();
        self.store.write(|write| {
            let roster: Roster = Roster::of(write)?;
            let keeps_one = |role: &str| [MANAGER, TEAM_LEAD].contains(&role);
            let member = roster.by_session(session);
            if member.is_none_or(|member| keeps_one(&member.role)) {
                return Ok(());
            }
            let mut actions = roster.known_to(session, conversation).to_vec();
            let before = actions.len();
            for action in &given {
                if !actions.contains(action) {
                    actions.push(action.clone());
                }
            }
            if actions.len() == before {
                return Ok(());
            }
            let holds = Change::Holds(Holds {
                at: write.now().into(),
                session: session.clone(),
                conversation: conversation.to_owned(),
                actions,
                begun: false,
            });
            Ok::<_, CompanyError>(write.add_rows(&[holds], "holds")?)
        })
    }
}
