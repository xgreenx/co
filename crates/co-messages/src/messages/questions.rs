//! A task's questions as the log holds them: one asked, one passed on to who answers next, one ended; and what is open.

use std::collections::BTreeMap;

use co_core::details::{Choice, Say};
use co_core::{At, Lenient, QuestionId, TaskId};
use serde::{Deserialize, Deserializer, Serialize};

use super::record::MessageId;
use crate::question::{About, Whom};

/// A question of a task, as its asker put it. Its text never changes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Question {
    /// Its id.
    pub id: QuestionId,
    /// When it was asked.
    pub at: At,
    /// The asking member's session.
    pub asker: String,
    /// The task, and its row, it is asked for.
    #[serde(flatten)]
    pub about: About,
    /// The question, in one line.
    pub what: String,
    /// The situation.
    pub why: String,
    /// The answers it offers and what follows each; none asks for free words.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub choices: Vec<Choice>,
    /// The answer its asker recommends.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recommend: Option<Say>,
    /// Why.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub because: String,
    /// Who else is blocked until the answer.
    #[serde(default, deserialize_with = "Whom::known", skip_serializing_if = "Vec::is_empty")]
    pub needs: Vec<Whom>,
    /// Who else hears the answer.
    #[serde(default, deserialize_with = "Whom::known", skip_serializing_if = "Vec::is_empty")]
    pub told: Vec<Whom>,
}

/// A question asked, with the ask that carries it to who answers it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Asked {
    /// The question.
    #[serde(flatten)]
    pub question: Question,
    /// The role that answers it.
    pub to: String,
    /// The ask.
    pub ask: MessageId,
}

/// A question passed on by who could not answer it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Passed {
    /// The question.
    pub id: QuestionId,
    /// The passing member's session.
    pub by: String,
    /// When.
    pub at: At,
    /// The role that answers it now.
    pub to: String,
    /// The ask that carries it there.
    pub ask: MessageId,
    /// What the passing member advises.
    pub advice: String,
}

/// A question's end.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ended {
    /// The question.
    pub id: QuestionId,
    /// The session of the member who ended it.
    pub by: String,
    /// When.
    pub at: At,
    /// How.
    pub how: How,
}

/// How a question ended.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "end", rename_all = "snake_case")]
pub enum How {
    /// Answered.
    Answered {
        /// The answer's words.
        words: String,
        /// Whom its asker named and the answer left out.
        #[serde(default, deserialize_with = "Whom::known", skip_serializing_if = "Vec::is_empty")]
        struck: Vec<Whom>,
    },
    /// Taken back by its asker, which answers nothing.
    TakenBack,
    /// In a way this co does not know, which a later one wrote.
    #[serde(other)]
    Unknown,
}

impl Whom {
    /// The list as this co knows it: one of a kind a later co wrote is left out.
    fn known<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<Whom>, D::Error> {
        let listed: Vec<Lenient<Whom>> = Vec::deserialize(deserializer)?;
        Ok(listed.into_iter().filter_map(Lenient::into_option).collect())
    }
}

/// What a member who passed a question on advised.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Advice {
    /// The member's session.
    pub by: String,
    /// Its words.
    pub words: String,
}

/// A question nobody ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Open {
    /// The question.
    pub question: Question,
    /// The role that answers it.
    pub to: String,
    /// Since when that role has it.
    pub since: At,
    /// The ask that carries it there.
    pub ask: MessageId,
    /// The ask its asker sent, which the answer answers.
    pub first: MessageId,
    /// The advice of each member who passed it on, in order.
    pub advice: Vec<Advice>,
}

/// Every question the log holds.
#[derive(Debug, Default)]
pub struct Questions {
    open: BTreeMap<QuestionId, Open>,
    ended: BTreeMap<QuestionId, Ended>,
    last: Option<QuestionId>,
}

impl Questions {
    pub(crate) fn asked(&mut self, asked: &Asked) {
        let Asked { question, to, ask } = asked;
        self.last = self.last.max(Some(question.id));
        self.open.insert(
            question.id,
            Open {
                question: question.clone(),
                to: to.clone(),
                since: question.at,
                ask: *ask,
                first: *ask,
                advice: Vec::new(),
            },
        );
    }

    /// Folds `passed` in; the ask that carried the question until then.
    pub(crate) fn passed(&mut self, passed: &Passed) -> Option<MessageId> {
        let open = self.open.get_mut(&passed.id)?;
        let before = open.ask;
        open.to.clone_from(&passed.to);
        open.since = passed.at;
        open.ask = passed.ask;
        open.advice.push(Advice {
            by: passed.by.clone(),
            words: passed.advice.clone(),
        });
        Some(before)
    }

    /// Folds `ended` in; the ask that carried the question until then.
    pub(crate) fn end(&mut self, ended: &Ended) -> Option<MessageId> {
        let open = self.open.remove(&ended.id)?;
        self.ended.insert(ended.id, ended.clone());
        Some(open.ask)
    }

    /// The id the next question gets.
    pub fn next(&self) -> QuestionId {
        self.last.map_or(QuestionId::after(0), QuestionId::next)
    }

    /// The question `id` while nobody ended it.
    pub fn get(&self, id: QuestionId) -> Option<&Open> {
        self.open.get(&id)
    }

    /// How `id` ended; none while it is open, and for an id no question has.
    pub fn ended(&self, id: QuestionId) -> Option<&Ended> {
        self.ended.get(&id)
    }

    /// The open questions of `task`, in the order asked.
    pub fn of(&self, task: &TaskId) -> Vec<QuestionId> {
        let open = self.open().filter(|open| open.question.about.task == *task);
        open.map(|open| open.question.id).collect()
    }

    /// The open questions, in the order asked.
    pub fn open(&self) -> impl Iterator<Item = &Open> {
        self.open.values()
    }
}
