//! Which actions the conversation of a chat knows.

use std::{
    cmp::Reverse,
    collections::{
        BTreeMap,
        BTreeSet,
    },
    ops::Not,
};

use co_core::{
    At,
    CompanyRoles,
    NamesChange,
    TaskId,
};
use serde::{
    Deserialize,
    Serialize,
};

use super::{
    Member,
    Roster,
};
use crate::{
    action::{
        Act,
        Action,
    },
    order::Subtask,
    task::Task,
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
    /// The actions. The content is kept by one of them ([`Action::keeper`]), wherever it lies.
    pub actions: Vec<Action>,
    /// Whether the daemon began the conversation, empty, for the action. A member's line never says it; one that names the same
    /// actions as the line before leaves it standing.
    #[serde(default, skip_serializing_if = "Not::not")]
    pub begun: bool,
    /// Those of them that it is given now, though it may have known them before.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub given: Vec<Action>,
}

/// The researches whose questions a conversation answers beside what it knows. The daemon alone writes it, behind the
/// [`Holds`] that names them too. It stands until the conversation is given something else or goes to another chat.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Answers {
    /// When.
    pub at: At,
    /// The chat, by its member's session.
    pub session: String,
    /// The conversation, by the name that its transcript has.
    pub conversation: String,
    /// All of them.
    pub researches: Vec<Action>,
}

/// Who tells which conversation runs a command.
pub trait TellsConversation {
    /// The conversation, as the processes above the command name it; one that a `/clear` began counts by the word of `roster`.
    /// None where nobody knows it.
    fn conversation(&self, roster: &Roster) -> Option<String>;
}

/// A conversation that is known by its name.
impl TellsConversation for String {
    fn conversation(&self, _: &Roster) -> Option<String> {
        Some(self.clone())
    }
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
    /// When it began empty; none for one from before the log told it.
    began: Option<At>,
    /// Since when it knows each action in its chat, and by which line of the log: two may be of one moment.
    since: BTreeMap<Action, (At, usize)>,
    /// The researches that its member took on beside the rest, by the daemon's own word.
    beside: Vec<Action>,
}

impl Known {
    /// When it was given the last of its actions.
    fn last(&self) -> Option<(At, usize)> {
        self.since.values().max().copied()
    }

    /// When it was given `action`, where nothing was given to it after that.
    fn gave_last(&self, action: &Action) -> Option<(At, usize)> {
        self.last()
            .filter(|last| self.since.get(action) == Some(last))
    }
}

/// What a conversation holds, wherever that lies.
#[derive(Clone, Debug, PartialEq)]
struct Content {
    /// All that it knows.
    actions: Vec<Action>,
    /// The chat that it was last in, by its member's session.
    session: String,
    /// Whether the daemon began it, as its newest line says.
    begun: bool,
    /// When it began empty; none for one from before the log told it.
    began: Option<At>,
    /// The same of what the same action kept before its newest line, for a [`Laid`](super::Laid) that does not say it.
    stood: Option<At>,
}

/// What the log says of the conversations that were given an action.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Holdings {
    /// By the name of each.
    known: BTreeMap<String, Known>,
    /// Each content, by the one of its actions that it is kept by. Of two that are kept by the same one the newer counts.
    contents: BTreeMap<Action, Content>,
    /// How many lines were read.
    lines: usize,
}

impl Holdings {
    pub(crate) fn add(&mut self, mut holds: Holds) {
        self.lines += 1;
        let before = self.known.remove(&holds.conversation);
        // One that no line named before knows nothing yet. Any other is the same one still, whichever of its actions are left.
        let began = before.as_ref().map_or(Some(holds.at), |one| one.began);
        let before = before.filter(|one| one.holds.session == holds.session);
        // A take of the same again puts nothing into it.
        let is_same = !holds.begun
            && before
                .as_ref()
                .is_some_and(|one| one.holds.begun && one.holds.actions == holds.actions);
        holds.begun |= is_same;
        // That says nothing of another content which the same action keeps, and which may lie in the store meanwhile.
        if !is_same && let Some(keeper) = Action::keeper(&holds.actions) {
            let stood = self.contents.get(keeper).and_then(|one| one.began);
            let content = Content {
                actions: holds.actions.clone(),
                session: holds.session.clone(),
                begun: holds.begun,
                began,
                stood,
            };
            self.contents.insert(keeper.clone(), content);
        }
        // A take of the same questions again gives it nothing else.
        let beside = before.as_ref().filter(|one| {
            one.holds.actions == holds.actions
                && holds.given.iter().all(|action| one.beside.contains(action))
        });
        let beside = beside.map(|one| one.beside.clone()).unwrap_or_default();
        // What it knew before it knows since then.
        let before = before.map(|one| one.since).unwrap_or_default();
        let new = (holds.at, self.lines);
        let since = holds.actions.iter().map(|action| {
            let known = before.get(action).copied();
            let known = known.filter(|_| !holds.given.contains(action));
            let since = known.unwrap_or(new);
            (action.clone(), since)
        });
        let known = Known {
            since: since.collect(),
            began,
            holds,
            beside,
        };
        self.known.insert(known.holds.conversation.clone(), known);
    }

    /// Notes which questions a conversation answers beside the rest; nothing of one that lies in another chat.
    pub(crate) fn answers(&mut self, answers: Answers) {
        let known = self.known.get_mut(&answers.conversation);
        if let Some(known) = known.filter(|one| one.holds.session == answers.session) {
            known.beside = answers.researches;
        }
    }

    /// The content of `conversation` was laid there, which `began` then, `Some(None)` where nobody knows when; none where the line
    /// does not say it, and it is the one that was stored.
    pub(crate) fn laid(&mut self, conversation: &str, began: Option<Option<At>>) {
        let Some(known) = self.known.get_mut(conversation) else {
            return;
        };
        let keeper = Action::keeper(&known.holds.actions);
        if let Some(one) = keeper.and_then(|keeper| self.contents.get_mut(keeper)) {
            one.began = began.unwrap_or(one.stood);
            known.began = one.began;
        }
    }

    /// The chat of `session` runs `conversation` since `at`, if another one did.
    pub(crate) fn runs(&mut self, conversation: &str, session: &str, at: At) {
        self.lines += 1;
        if let Some(Known {
            holds,
            since,
            beside,
            ..
        }) = self.known.get_mut(conversation)
            && holds.session != session
        {
            session.clone_into(&mut holds.session);
            // The daemon began it for the other chat.
            holds.begun = false;
            beside.clear();
            since
                .values_mut()
                .for_each(|since| *since = (at, self.lines));
        }
    }

    /// The conversation of the chat of `session` that was given an action last.
    fn last_of(&self, session: &str) -> Option<&str> {
        let own = self.known.values();
        let own = own.filter(|one| one.holds.session == session);
        let last = own.max_by_key(|one| one.last())?;
        Some(&last.holds.conversation)
    }
}

impl Roster {
    /// The conversations that know `action`, the one that it was given to last first. None where the content lies in no chat:
    /// it went for another's.
    pub fn holding(&self, action: &Action) -> Vec<Holding<'_>> {
        let all = self.holdings.known.values();
        let mut known: Vec<((At, usize), &Holds)> = all
            .filter_map(|one| Some((*one.since.get(action)?, &one.holds)))
            .collect();
        known.sort_by_key(|(since, _)| Reverse(*since));
        let holding = known.into_iter().map(|((since, _), holds)| {
            let Holds {
                session,
                conversation,
                ..
            } = holds;
            // Who left the staff runs nothing.
            let runs = self.by_session(session).and_then(|_| self.runs(session));
            Holding {
                session,
                conversation,
                since,
                runs: runs == Some(conversation),
            }
        });
        holding.collect()
    }

    /// When `conversation` was last given `action` in the chat of `session`; none where it does not know it there.
    pub fn given_at(
        &self,
        (session, conversation): (&str, &str),
        action: &Action,
    ) -> Option<At> {
        let known = self.holdings.known.get(conversation);
        let known = known.filter(|one| one.holds.session == session)?;
        Some(known.since.get(action)?.0)
    }

    /// What the conversation that the chat of `session` runs was given last, since the chat came there: several where nothing tells
    /// which. None where its member began it or chose it.
    pub fn came_for(&self, session: &str) -> Vec<&Action> {
        let running = self.running.get(session);
        let running = running.filter(|_| !self.lent.contains_key(session));
        let known = running.and_then(|running| {
            let known = self.holdings.known.get(&running.conversation)?;
            let last = known.last()?;
            let is_since = known.holds.session == session && last.0 >= running.since;
            is_since.then_some((known, last))
        });
        let Some((known, last)) = known else {
            return Vec::new();
        };
        let all = known.since.iter().filter(|(_, since)| **since == last);
        let all: Vec<&Action> = all.map(|(action, _)| action).collect();
        let given = all.iter().filter(|one| known.holds.given.contains(one));
        let given: Vec<&Action> = given.copied().collect();
        if given.is_empty() { all } else { given }
    }

    /// Whether the last that `conversation` was given in the chat of `session` holds `action`, which no other one was given since.
    pub fn was_given_last(
        &self,
        action: &Action,
        (session, conversation): (&str, &str),
    ) -> bool {
        let known = self.holdings.known.get(conversation);
        let known = known.filter(|one| one.holds.session == session);
        let since = known.and_then(|known| known.gave_last(action));
        since.is_some_and(|since| {
            let mut all = self.holdings.known.values();
            all.all(|one| one.since.get(action) <= Some(&since))
        })
    }

    /// Whether the conversation that the chat of `member` runs was given the work on `row` of `task` last, whoever else was
    /// given it since.
    pub fn is_on(&self, member: &Member, task: &TaskId, row: &str) -> bool {
        let row = Subtask {
            task: task.clone(),
            row: row.to_owned(),
        };
        let work = Action::work(CompanyRoles::position_of(&member.role), row);
        let known = self
            .runs(&member.session)
            .and_then(|runs| self.holdings.known.get(runs));
        let known = known.filter(|one| one.holds.session == member.session);
        known.is_some_and(|known| known.gave_last(&work).is_some())
    }

    /// Every action that a conversation was given. Some may be over: their tasks tell.
    pub fn given(&self) -> BTreeSet<&Action> {
        let chats = self.holdings.known.values();
        let chats = chats.flat_map(|one| &one.holds.actions);
        let contents = self.holdings.contents.values();
        let contents = contents.flat_map(|one| &one.actions);
        chats.chain(contents).collect()
    }

    /// The researches among them.
    pub fn researches(&self) -> impl Iterator<Item = &Action> {
        let given = self.given().into_iter();
        given.filter(|action| matches!(action.act, Act::Research(_)))
    }

    /// The actions by which the contents that know `action` are kept, wherever they lie.
    pub fn kept_by(&self, action: &Action) -> impl Iterator<Item = &Action> {
        let contents = self.holdings.contents.iter();
        let know = contents.filter(move |(_, one)| one.actions.contains(action));
        know.map(|(keeper, _)| keeper)
    }

    /// All that the content knows which `keeper` keeps, and whether the daemon began it.
    pub fn content(&self, keeper: &Action) -> (&[Action], bool) {
        let known = self.holdings.contents.get(keeper);
        known.map_or((&[], false), |one| (&one.actions, one.begun))
    }

    /// The session of the member whose chat was the last to go on in the content that `keeper` keeps; none where the log tells of
    /// none.
    pub fn last_in(&self, keeper: &Action) -> Option<&str> {
        let content = self.holdings.contents.get(keeper)?;
        Some(&content.session)
    }

    /// When the content that `keeper` keeps began empty; none where the log does not tell it.
    pub fn began(&self, keeper: &Action) -> Option<At> {
        self.holdings.contents.get(keeper)?.began
    }

    /// When `conversation` began empty; none where the log does not tell it.
    pub fn conversation_began(&self, conversation: &str) -> Option<At> {
        self.holdings.known.get(conversation)?.began
    }

    /// The actions of the conversation that the chat of each member runs, by the member's session: the one that it was given
    /// last first, and those of one take in its order.
    pub fn in_chats(&self) -> impl Iterator<Item = (&str, Vec<&Action>)> {
        self.members().iter().filter_map(|member| {
            let session = member.session.as_str();
            Some((session, self.in_chat(session)?))
        })
    }

    /// The same of the chat of `session`; none where no conversation of it was given an action.
    fn in_chat(&self, session: &str) -> Option<Vec<&Action>> {
        let known = self.holdings.known.get(self.runs(session)?)?;
        let known = Some(known).filter(|one| one.holds.session == session)?;
        let mut actions: Vec<&Action> = known.holds.actions.iter().collect();
        actions.sort_by_key(|action| Reverse(known.since.get(*action)));
        Some(actions)
    }

    /// When the conversation that the chat of `session` runs was given the last of its actions.
    pub fn given_last(&self, session: &str) -> Option<At> {
        let known = self.holdings.known.get(self.runs(session)?)?;
        let known = Some(known).filter(|one| one.holds.session == session)?;
        known.last().map(|(at, _)| at)
    }

    /// What `conversation` knows in the chat of `session`.
    pub fn known_to(&self, session: &str, conversation: &str) -> &[Action] {
        self.told_of(session, conversation).0
    }

    /// What the content knows that lies under the name `conversation` in the chat of `session`: of one that is lent to it for a
    /// summary what is summed up, else what its own conversation knows.
    pub fn lies_in(&self, session: &str, conversation: &str) -> &[Action] {
        let running = self.running.get(session);
        let runs = running.is_some_and(|running| running.conversation == conversation);
        match self.lent.get(session).filter(|_| runs) {
            Some(lent) => &lent.actions,
            None => self.known_to(session, conversation),
        }
    }

    /// All that `conversation` knows in the chat of `session`, and whether the daemon began it: by its own newest line, where
    /// [`Roster::content`] goes by the newest of all that one action keeps.
    pub fn told_of(&self, session: &str, conversation: &str) -> (&[Action], bool) {
        let known = self.holdings.known.get(conversation);
        let known = known.filter(|one| one.holds.session == session);
        known.map_or((&[], false), |one| (&one.holds.actions, one.holds.begun))
    }

    /// Whether a command of the chat of `session`, whose conversation `runs` tells, comes from the one that was begun for the
    /// review of `change`, which `task` holds, in `role`: it knows that alone. Who wrote the change reviews it from no other one.
    /// None of a chat whose conversation nobody wrote down.
    pub fn reviews_apart(
        &self,
        (session, runs): (&str, &dyn TellsConversation),
        task: &Task,
        (change, role): (&impl NamesChange, &str),
    ) -> bool {
        self.runs_for((session, runs))
            .and_then(|action| action.reviews(&task.names_of(change)))
            .is_some_and(|as_role| *as_role == *role)
    }

    /// What the conversation was begun for, by the daemon's own word, from which a command of the chat of `session` comes, as
    /// `runs` tells; none where that is another one than this log says the chat runs.
    pub fn runs_for(
        &self,
        (session, runs): (&str, &dyn TellsConversation),
    ) -> Option<&Action> {
        let action = self.begun_for(session)?;
        let running = &self.running.get(session)?.conversation;
        (runs.conversation(self).as_ref() == Some(running)).then_some(action)
    }

    /// What the conversation that the chat of `session` runs was begun for, by the daemon's own word; none where it knows more
    /// than that, for a chat whose conversation nobody wrote down, and while another one lies there for its summary.
    pub fn begun_for(&self, session: &str) -> Option<&Action> {
        if self.lent.contains_key(session) {
            return None;
        }
        let running = self.running.get(session)?;
        let holds = &self.holdings.known.get(&running.conversation)?.holds;
        match &*holds.actions {
            [action] if holds.begun && holds.session == session => Some(action),
            _ => None,
        }
    }

    /// The researches whose questions the chat of `session` answers, by the daemon's own word: the one that its conversation was
    /// begun for, or those that its member took on beside what that knows, until the conversation is given something else.
    pub fn answers(&self, session: &str) -> impl Iterator<Item = &Action> {
        let running = self.running.get(session);
        let running = running.filter(|_| !self.lent.contains_key(session));
        let known =
            running.and_then(|running| self.holdings.known.get(&running.conversation));
        let known = known.filter(|known| known.holds.session == session);
        let beside = known.into_iter().flat_map(|known| &known.beside);
        let begun = self.begun_for(session);
        let begun = begun.filter(|action| matches!(action.act, Act::Research(_)));
        begun.into_iter().chain(beside)
    }

    /// What the conversation is on that the chat of `session` runs, by the daemon's own word: what it was begun for first, then
    /// the researches that it answers.
    pub fn works_on(&self, session: &str) -> impl Iterator<Item = &Action> {
        let begun = self.begun_for(session).into_iter();
        begun.chain(self.answers(session))
    }

    /// All that whoever runs `conversation` in the chat of `session` has before it: what that conversation knows, what the chat was
    /// given and answers, and what it has for a summary.
    pub fn has_before_it(
        &self,
        session: &str,
        conversation: &str,
    ) -> impl Iterator<Item = &Action> {
        let lent = self.lent.get(session).into_iter();
        self.known_to(session, conversation)
            .iter()
            .chain(self.in_chat(session).unwrap_or_default())
            .chain(self.answers(session))
            .chain(lent.flat_map(|lent| &lent.actions))
    }

    /// The member at work whose chat answers the questions at `research`, but for that of `session`.
    pub fn other_answers(&self, research: &Action, session: &str) -> Option<&Member> {
        self.members().iter().find(|member| {
            member.session != session
                && self.rest_of(&member.name).is_none()
                && self.answers(&member.session).any(|one| one == research)
        })
    }

    /// The actions that a command in the chat of `session` may be started from: those that its conversation knows, the one that it
    /// was given last first. None for a chat whose conversation nobody wrote down, and while another one lies there for its summary.
    pub(crate) fn may_start(&self, session: &str) -> Vec<&Action> {
        let is_known =
            self.running.contains_key(session) && !self.lent.contains_key(session);
        let known = is_known.then(|| self.in_chat(session)).flatten();
        known.unwrap_or_default()
    }

    /// Whether a content that knows `action` lies in no chat that runs: another chat can go on in it.
    pub fn is_stored(&self, action: &Action) -> bool {
        let in_chats = |keeper: &Action| {
            let mut chats = self.holdings.known.values();
            chats.any(|one| Action::keeper(&one.holds.actions) == Some(keeper))
        };
        self.kept_by(action).any(|keeper| !in_chats(keeper))
            || self.holding(action).iter().any(|one| !one.runs)
    }

    /// Whether the chat of `session` has a conversation for a summary of the work on row `row` of `task`.
    pub fn has_lent(&self, session: &str, task: &str, row: &str) -> bool {
        let lent = self.lent.get(session);
        lent.is_some_and(|lent| {
            lent.actions.iter().any(|action| {
                matches!(&action.act, Act::Work(of) if of.task.as_str() == task && of.row == row)
            })
        })
    }

    /// The conversation that the chat of `session` runs: where nobody wrote down which, the last that was given an action.
    fn runs(&self, session: &str) -> Option<&str> {
        match self.running.get(session) {
            Some(running) => Some(&running.conversation),
            None => self.holdings.last_of(session),
        }
    }
}
