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
    /// Writes down that the caller's `conversation` was given `actions` beside what it knows; nothing where it was
    /// given them all last. A row that another member took since is left out: theirs counts for it. A team lead and the manager keep one conversation for all they do, so nothing is written of them.
    pub fn given_to(
        &self,
        conversation: &str,
        actions: impl IntoIterator<Item = Action>,
    ) -> Result<(), CompanyError> {
        let session = &self.session.id;
        let given: Vec<Action> = actions.into_iter().collect();
        let store = self.store.reading();
        let mut anothers: Vec<Action> = Vec::new();
        for action in store.roster()?.known_to(session, conversation) {
            if action.is_anothers(store, session)? {
                anothers.push(action.clone());
            }
        }
        self.store.write(|write| {
            let roster: Roster = Roster::of(write)?;
            let keeps_one = |role: &str| [MANAGER, TEAM_LEAD].contains(&role);
            let member = roster.by_session(session);
            if member.is_none_or(|member| keeps_one(&member.role)) {
                return Ok(());
            }
            let is_last = |action: &Action| {
                let holding = roster.holding(action);
                holding.first().is_some_and(|one| {
                    one.session == session && one.conversation == conversation
                })
            };
            let mut new: Vec<Action> = Vec::new();
            for action in &given {
                if !is_last(action) && !new.contains(action) {
                    new.push(action.clone());
                }
            }
            if new.is_empty() {
                return Ok(());
            }
            let mut actions = roster.known_to(session, conversation).to_vec();
            actions.retain(|action| !anothers.contains(action));
            for action in &new {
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
                given: new,
            });
            Ok::<_, CompanyError>(write.add_rows(&[holds], "holds")?)
        })
    }
}
