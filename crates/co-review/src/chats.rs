//! What the chat of each member holds, as its title and the owner's page tell it.

use std::collections::BTreeMap;

use co_core::{
    At,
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
    /// with what it waits for.
    pub fn chats(
        &self,
        roster: &Roster,
    ) -> Result<BTreeMap<String, InChat>, CompanyError> {
        let store = self.store.as_ref();
        let mut endings = Endings::of(store);
        let mut last: BTreeMap<&str, (At, Action)> = BTreeMap::new();
        for name in roster.given() {
            let running = roster.holding(name).into_iter().filter(|one| one.runs);
            for one in running {
                let newer = last
                    .get(one.session)
                    .is_none_or(|(since, _)| *since <= one.since);
                if newer && !endings.is_over(name)? {
                    last.insert(one.session, (one.since, endings.shown(name)?));
                }
            }
        }
        if last.is_empty() {
            return Ok(BTreeMap::new());
        }
        let now = self.each_now(roster)?;
        let tasks = store.tasks()?;
        let chats = last.into_iter().map(|(session, (_, action))| {
            let waits = match &action.act {
                Act::Work(row) => now.get(session).and_then(|now| now.waits_for(row)),
                Act::Review { change, .. } => {
                    let task = tasks.task_of(&change.subject());
                    let review = task.map(|task| Reviewing {
                        task,
                        change,
                        session,
                        role: &action.role,
                    });
                    review
                        .and_then(|review| review.waits_for())
                        .map(str::to_owned)
                }
                _ => None,
            };
            (session.to_owned(), InChat { action, waits })
        });
        Ok(chats.collect())
    }
}
