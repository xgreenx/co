//! Which free chat goes on with the questions that wait at a research.

use std::collections::BTreeSet;

use co_core::{
    CompanyRoles,
    Refusal,
};
use co_store::{
    action::Action,
    roster::Roster,
};

use super::exchange::Next;

/// The researches that something waits at, and the chats that may go on with them.
pub struct Offers<'o> {
    /// The staff.
    pub roster: &'o Roster,
    /// Those that nobody works on, the one that waits longest first.
    pub waiting: Vec<Action>,
    /// The sessions of the chats that are free and change their conversation.
    pub free: BTreeSet<String>,
}

impl Offers<'_> {
    /// Each research with the chat that goes on with it: that of a free member of its role, which nothing `keeps` as it is. One
    /// that no chat can go on with yet is left out.
    pub fn next(
        mut self,
        keeps: impl Fn(&str) -> Result<bool, Refusal>,
    ) -> Result<Vec<Next>, Refusal> {
        let chats = self.roster.members().iter();
        let begun = chats.filter_map(|member| self.roster.begun_for(&member.session));
        // The staff log may know more than who told what waits.
        let run: BTreeSet<&Action> = begun.collect();
        let mut next: Vec<Next> = Vec::new();
        for action in &self.waiting {
            if run.contains(action) || next.iter().any(|one| one.action == *action) {
                continue;
            }
            for member in self.roster.members() {
                let session = &member.session;
                if CompanyRoles::position_of(&member.role) == action.role.as_str()
                    && self.roster.rest_of(&member.name).is_none()
                    && self.free.contains(session)
                    && !keeps(session)?
                {
                    self.free.remove(session);
                    next.push(Next {
                        session: session.clone(),
                        action: action.clone(),
                        apart: false,
                        read: Vec::new(),
                    });
                    break;
                }
            }
        }
        Ok(next)
    }
}
