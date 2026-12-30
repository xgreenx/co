//! Which actions the conversation of a chat knows.

use std::{
    cmp::Reverse,
    collections::BTreeMap,
};

use co_core::{
    At,
    NamesChange,
};
use serde::{
    Deserialize,
    Serialize,
};

use super::Roster;
use crate::{
    action::{
        Act,
        Action,
    },
    task::{
        Of,
        Task,
    },
};

/// All that the conversation of a chat knows since a moment. A later line on the same conversation takes the place of this
/// one: its actions were joined by another, or its content went for that of another one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Holds {
    /// When.
    pub at: At,
    /// The chat, by its member's session.
    pub session: String,
    /// The conversation, by the name that its transcript has.
    pub conversation: String,
    /// The actions. The content is kept by the first one, wherever it lies.
    pub actions: Vec<Action>,
}

/// A conversation that knows an action.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Holding<'r> {
    /// The chat that ran it last, by its member's session.
    pub session: &'r str,
    /// The conversation.
    pub conversation: &'r str,
    /// Since when.
    pub since: At,
    /// Whether the chat runs it now.
    pub runs: bool,
}

/// What a conversation knows by its newest line.
#[derive(Clone, Debug, PartialEq)]
struct Known {
    holds: Holds,
    /// Which line of the log it is: two may be of one moment.
    line: usize,
}

/// What the log says of the conversations that were given an action.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Holdings {
    /// By the name of each.
    known: BTreeMap<String, Known>,
    /// Each action that a line named, with the one that the content is kept by.
    kept_by: BTreeMap<Action, Action>,
    /// How many lines were read.
    lines: usize,
}

impl Holdings {
    pub(crate) fn add(&mut self, holds: Holds) {
        self.lines += 1;
        if let Some(first) = holds.actions.first() {
            let named = holds.actions.iter().cloned();
            self.kept_by
                .extend(named.map(|action| (action, first.clone())));
        }
        let known = Known {
            line: self.lines,
            holds,
        };
        self.known.insert(known.holds.conversation.clone(), known);
    }

    /// The chat of `session` runs `conversation` since `at`, if another one did.
    pub(crate) fn runs(&mut self, conversation: &str, session: &str, at: At) {
        self.lines += 1;
        if let Some(Known { holds, line }) = self.known.get_mut(conversation)
            && holds.session != session
        {
            session.clone_into(&mut holds.session);
            (holds.at, *line) = (at, self.lines);
        }
    }

    /// The conversation of the chat of `session` that was given an action last.
    fn last_of(&self, session: &str) -> Option<&str> {
        let own = self.known.values();
        let own = own.filter(|one| one.holds.session == session);
        let last = own.max_by_key(|one| (one.holds.at, one.line))?;
        Some(&last.holds.conversation)
    }
}

impl Roster {
    /// The conversations that know `action`, the one that it was given to last first. None where the content lies in no chat:
    /// it went for another's.
    pub fn holding(&self, action: &Action) -> Vec<Holding<'_>> {
        let all = self.holdings.known.values();
        let mut known: Vec<&Known> = all
            .filter(|one| one.holds.actions.contains(action))
            .collect();
        known.sort_by_key(|one| Reverse((one.holds.at, one.line)));
        let holding = known.into_iter().map(|one| {
            let Holds {
                at,
                session,
                conversation,
                ..
            } = &one.holds;
            Holding {
                session,
                conversation,
                since: *at,
                runs: self.runs(session) == Some(conversation),
            }
        });
        holding.collect()
    }

    /// Every action that a conversation was given, each with the one that the content is kept by. Some may be over: their
    /// tasks tell.
    pub fn given(&self) -> &BTreeMap<Action, Action> {
        &self.holdings.kept_by
    }

    /// What `conversation` knows in the chat of `session`.
    pub fn known_to(&self, session: &str, conversation: &str) -> &[Action] {
        let known = self.holdings.known.get(conversation);
        let known = known.filter(|one| one.holds.session == session);
        known.map(|one| &*one.holds.actions).unwrap_or_default()
    }

    /// All that the conversation which the chat of `session` runs now knows. Some may be over: their tasks tell.
    pub fn actions_of(&self, session: &str) -> &[Action] {
        let runs = self.runs(session);
        runs.map(|name| self.known_to(session, name))
            .unwrap_or_default()
    }

    /// Whether the conversation that the chat of `session` runs was begun for the review of `change`, which `task` holds, in
    /// `role`: it knows that alone. Who wrote the change reviews it from no other one. None of a chat whose conversation
    /// nobody wrote down.
    pub fn reviews_apart(
        &self,
        session: &str,
        task: &Task,
        (change, role): (&impl NamesChange, &str),
    ) -> bool {
        self.begun_for(session)
            .and_then(Action::reviewed)
            .is_some_and(|(of, as_role)| *as_role == *role && task.is_one(change, of))
    }

    /// What the conversation that the chat of `session` runs was begun for; none where it knows more than that, and for a
    /// chat whose conversation nobody wrote down.
    pub fn begun_for(&self, session: &str) -> Option<&Action> {
        match self.known_now(session) {
            [action] => Some(action),
            _ => None,
        }
    }

    /// Whether the conversation that the chat of `session` runs knows the work on one of the rows that `change` is for, of
    /// `task`.
    pub fn knows_work(
        &self,
        session: &str,
        task: &Task,
        change: &impl NamesChange,
    ) -> bool {
        let rows = task.rows_of(change, Of::Any);
        self.known_now(session).iter().any(|action| {
            matches!(&action.act, Act::Work(row) if row.task.as_str() == task.id && rows.contains(&row.row))
        })
    }

    /// What the conversation knows that the staff log says the chat of `session` runs.
    fn known_now(&self, session: &str) -> &[Action] {
        let running = self.running.get(session);
        running
            .map(|running| self.known_to(session, &running.conversation))
            .unwrap_or_default()
    }

    /// The conversation that the chat of `session` runs: where nobody wrote down which, the last that was given an action.
    fn runs(&self, session: &str) -> Option<&str> {
        match self.running.get(session) {
            Some(running) => Some(&running.conversation),
            None => self.holdings.last_of(session),
        }
    }
}
