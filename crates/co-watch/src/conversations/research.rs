//! Which free chat goes on with the questions that wait at a research.

use std::collections::{
    BTreeMap,
    BTreeSet,
};

use co_core::{
    CompanyRoles,
    Refusal,
};
use co_messages::messages::mailroom::AskedResearch;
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
    pub waiting: Vec<AskedResearch>,
    /// The sessions of the chats that change their conversation, busy or not.
    pub able: &'o BTreeSet<String>,
    /// Those of `able` that are free.
    pub free: BTreeSet<String>,
    /// What the chats that are on their way go on with, by session: one that is free still goes on to its research.
    pub going: &'o BTreeMap<String, Action>,
}

impl Offers<'_> {
    /// Each research with the chat that goes on with it: that of a free member of its role, before others one that nothing
    /// `keeps` as it is, and of those the one that worked on it last. Of one that is kept the exchange looks again soon. One that
    /// the exchange cannot begin with, as `begins` tells, is passed over, and so is that of who asks there, while another of the
    /// role can come, now or once it is free.
    pub fn next(
        mut self,
        keeps: impl Fn(&str) -> Result<bool, Refusal>,
        begins: impl Fn(&str) -> bool,
    ) -> Result<Vec<Next>, Refusal> {
        let chats = self.roster.members().iter();
        let chats = chats.filter(|member| self.roster.rest_of(&member.name).is_none());
        let begun = chats.filter_map(|member| self.roster.begun_for(&member.session));
        // The staff log may know more than who told what waits.
        let run: BTreeSet<&Action> = begun.collect();
        let mut next: Vec<Next> = Vec::new();
        for AskedResearch { action, askers } in &self.waiting {
            if run.contains(action) || next.iter().any(|one| one.action == *action) {
                continue;
            }
            let going = self.going.iter().find(|(_, on)| *on == action);
            let going = going.filter(|(session, _)| self.free.contains(*session));
            let of_role = self.roster.members().iter().filter(|member| {
                CompanyRoles::position_of(&member.role) == action.role.as_str()
                    && self.roster.rest_of(&member.name).is_none()
            });
            let mut of_role: Vec<&String> =
                of_role.map(|member| &member.session).collect();
            let last = self.roster.last_in(action);
            of_role.sort_by_key(|session| Some(session.as_str()) != last);
            let mut others = of_role.iter().filter(|one| !askers.contains(**one));
            let comes = |session: &String| {
                let is_free =
                    self.free.contains(session) && !self.going.contains_key(session);
                self.able.contains(session) && (!is_free || begins(session))
            };
            let has_others = others.any(|one| comes(one));
            let mut chosen = None;
            for session in of_role {
                let is_able = self.free.contains(session)
                    && match going {
                        Some((goes, _)) => goes == session,
                        None => {
                            !self.going.contains_key(session)
                                && !(has_others && askers.contains(session))
                                && begins(session)
                        }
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
