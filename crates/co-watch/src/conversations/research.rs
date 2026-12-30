//! Which free chat goes on with the questions that wait at a research.

use std::collections::{
    BTreeMap,
    BTreeSet,
};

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
    /// What the chats that are on their way go on with, by session: one that is free still goes on to its research.
    pub going: &'o BTreeMap<String, Action>,
}

impl Offers<'_> {
    /// Each research with the chat that goes on with it: that of a free member of its role, before others one
    /// that nothing `keeps` as it is: of one that is kept the exchange looks again soon.
    pub fn next(
        mut self,
        keeps: impl Fn(&str) -> Result<bool, Refusal>,
    ) -> Result<Vec<Next>, Refusal> {
        let chats = self.roster.members().iter();
        let chats = chats.filter(|member| self.roster.rest_of(&member.name).is_none());
        let begun = chats.filter_map(|member| self.roster.begun_for(&member.session));
        // The staff log may know more than who told what waits.
        let run: BTreeSet<&Action> = begun.collect();
        let mut next: Vec<Next> = Vec::new();
        for action in &self.waiting {
            if run.contains(action) || next.iter().any(|one| one.action == *action) {
                continue;
            }
            let going = self.going.iter().find(|(_, on)| *on == action);
            let going = going.filter(|(session, _)| self.free.contains(*session));
            let mut chosen = None;
            for member in self.roster.members() {
                let session = &member.session;
                let is_able = CompanyRoles::position_of(&member.role)
                    == action.role.as_str()
                    && self.roster.rest_of(&member.name).is_none()
                    && self.free.contains(session)
                    && match going {
                        Some((goes, _)) => goes == session,
                        None => !self.going.contains_key(session),
                    };
                if !is_able {
                    continue;
                }
                if going.is_some() || !keeps(session)? {
                    chosen = Some(session);
                    break;
                }
                chosen = chosen.or(Some(session));
            }
            if let Some(session) = chosen {
                self.free.remove(session);
                next.push(Next {
                    session: session.clone(),
                    action: action.clone(),
                    // One that knows more is the chat's own work.
                    apart: true,
                    read: Vec::new(),
                });
            }
        }
        Ok(next)
    }
}
