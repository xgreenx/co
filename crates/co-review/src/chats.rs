//! What the chat of each member holds, as its title and the owner's page tell it.

use std::collections::BTreeMap;

use co_core::{
    ChangeName,
    Decision,
    NamesChange as _,
    RoleKey,
};
use co_store::{
    action::{
        Act,
        Action,
        Endings,
        InChat,
    },
    roster::Roster,
    store::ReadStore,
    task::{
        Task,
        Tasks as _,
        Voice,
    },
};

use crate::company::{
    Company,
    CompanyError,
};

/// What the review of a change in the place of one member waits for.
struct Reviewing<'t> {
    task: &'t Task,
    change: &'t ChangeName,
    session: &'t str,
    role: &'t RoleKey,
}

impl Reviewing<'_> {
    /// Whose move comes after the member's verdict on the newest commit; none before that verdict.
    fn waits_for(&self) -> Option<&'static str> {
        let own = self
            .task
            .verdicts_of(self.change, Voice::review(self.session), self.role)
            .pop()?;
        let on = self.change.subject();
        let head = self.task.head_of(&on, &self.task.thread(&on));
        (own.sha.as_ref() == head).then_some(match own.decision {
            Decision::Approve => "its merge",
            Decision::Changes => "its author",
        })
    }
}

impl<S: AsRef<ReadStore>> Company<'_, S> {
    /// What the conversation that each member of `roster` runs now was given last and is not over, by the member's session,
    /// with what it waits for. While that waits, a row that the member can go on with takes its place. A row that the member
    /// let go is none of its.
    pub fn chats(
        &self,
        roster: &Roster,
    ) -> Result<BTreeMap<String, InChat>, CompanyError> {
        let store = self.store.as_ref();
        let mut endings = Endings::of(store);
        let mut open: Vec<(&str, Vec<Action>)> = Vec::new();
        for (session, given) in roster.in_chats() {
            let mut actions = Vec::new();
            for action in given {
                if !endings.is_over(action)? {
                    actions.push(endings.shown(action)?);
                }
            }
            if !actions.is_empty() {
                open.push((session, actions));
            }
        }
        if open.is_empty() {
            return Ok(BTreeMap::new());
        }
        let now = self.each_now(roster)?;
        let tasks = store.tasks()?;
        let chats = open.into_iter().filter_map(|(session, actions)| {
            let now = now.get(session);
            let has = |action: &Action| match &action.act {
                Act::Work(row) => now.is_some_and(|now| now.has(row)),
                _ => true,
            };
            let mut held = actions.into_iter().filter(has).map(|action| {
                let task = action.act.task_in(&tasks);
                let waits = match &action.act {
                    Act::Work(row) => now.and_then(|now| now.waits_for(row)),
                    Act::Review { change, .. } => {
                        let review = task.map(|task| Reviewing {
                            task,
                            change,
                            session: task.member_id(session),
                            role: &action.role,
                        });
                        let waits = review.and_then(|review| review.waits_for());
                        waits.map(str::to_owned)
                    }
                    _ => None,
                };
                InChat {
                    task: task.and_then(|task| task.id.parse().ok()),
                    action,
                    waits,
                }
            });
            let last = held.next()?;
            let goes_on = |chat: &InChat| {
                chat.waits.is_none() && matches!(chat.action.act, Act::Work(_))
            };
            let instead = last.waits.as_ref().and_then(|_| held.find(goes_on));
            Some((session.to_owned(), instead.unwrap_or(last)))
        });
        Ok(chats.collect())
    }
}
