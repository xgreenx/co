//! A task's questions as the log holds them: one asked, one passed on to who answers next, one ended; and what is open.

use std::collections::{
    BTreeMap,
    BTreeSet,
};

use co_core::{
    At,
    DecisionId,
    DifferenceId,
    Lenient,
    QuestionId,
    TaskId,
    WordId,
    company::OWNER_WORD,
    details::{
        Choice,
        Say,
    },
};
use co_ledger::decisions::DifferenceState;
use co_store::raised::{
    Answer,
    Raised,
    RaisedId,
    Stands,
    TaskQuestions,
};
use serde::{
    Deserialize,
    Deserializer,
    Serialize,
};

use super::record::MessageId;
use crate::question::{
    About,
    Whom,
};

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
    /// Whether the task's other moves wait for the answer.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub blocks: bool,
    /// Who else is blocked until the answer.
    #[serde(
        default,
        deserialize_with = "Whom::known",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub needs: Vec<Whom>,
    /// Who else hears the answer.
    #[serde(
        default,
        deserialize_with = "Whom::known",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub told: Vec<Whom>,
    /// The difference from an order of the owner's that it asks about.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub difference: Option<DifferenceId>,
}

impl Question {
    /// Each text it holds.
    fn texts(&self) -> Vec<String> {
        // Every field is named: a new one does not build before its texts are here.
        let Question {
            id: _,
            at: _,
            asker: _,
            about,
            what,
            why,
            choices,
            recommend,
            because,
            blocks: _,
            needs: _,
            told: _,
            difference: _,
        } = self;
        let said = choices
            .iter()
            .flat_map(|choice| [choice.say.as_str(), &choice.then]);
        let written = [what.as_str(), why, because].into_iter().chain(said);
        let written = written
            .chain(recommend.as_ref().map(Say::as_str))
            .map(str::to_owned);
        written
            .chain(about.row.as_ref().map(ToString::to_string))
            .collect()
    }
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

/// A question put to the owner, as an item of the owner's list: by a manager, or by its asker where it is the owner's
/// to decide.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PutToOwner {
    /// The question.
    pub id: QuestionId,
    /// Whose session put it there.
    pub by: String,
    /// When.
    pub at: At,
    /// The item that asks it.
    pub item: u32,
    /// What that session advises.
    pub advice: String,
}

/// The decision that the owner's answer to a question became.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Decided {
    /// The question.
    pub id: QuestionId,
    /// The decision.
    pub decision: DecisionId,
    /// When.
    pub at: At,
}

/// A question's end.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ended {
    /// The question.
    pub id: QuestionId,
    /// The session of the member who ended it; the word's number where the owner did.
    pub by: String,
    /// When.
    pub at: At,
    /// How.
    pub how: How,
    /// The item of the owner's list that asks the same: what waits for the question waits for that item's end.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item: Option<u32>,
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
        #[serde(
            default,
            deserialize_with = "Whom::known",
            skip_serializing_if = "Vec::is_empty"
        )]
        struck: Vec<Whom>,
    },
    /// Answered by the owner on the page.
    Owner {
        /// The word that answers it.
        word: WordId,
        /// The line it settles; none for files without a text, which decide nothing by themselves.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        settles: Option<String>,
        /// The decision that the pressed choice replaces.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        replaces: Option<DecisionId>,
        /// The offered answer that the owner gave; none for other words, and in a line an earlier co wrote.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        chose: Option<Say>,
        /// What the owner's answer says; none for a sentence the program wrote, and in a line an earlier co wrote.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        words: Option<String>,
    },
    /// Answered by a decision the owner took elsewhere.
    Decision {
        /// The decision.
        decision: DecisionId,
        /// The owner's words that it records; none in a line an earlier co wrote.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        words: Option<String>,
    },
    /// Taken back by its asker, which answers nothing.
    TakenBack,
    /// In a way this co does not know, which a later one wrote.
    #[serde(other)]
    Unknown,
}

impl How {
    /// The answer a row that waits for one judges: a member's words or the owner's, of the page or of a decision.
    fn answer(&self) -> Answer {
        match self {
            How::Answered { words, .. } => Answer::Words(words.clone()),
            How::Owner {
                chose: Some(say),
                words: Some(words),
                ..
            } => Answer::Chosen {
                say: say.clone(),
                words: words.clone(),
            },
            How::Owner { words, .. } | How::Decision { words, .. } => {
                words.clone().map_or(Answer::Wordless, Answer::Words)
            }
            How::TakenBack => Answer::TakenBack,
            How::Unknown => Answer::Wordless,
        }
    }
}

impl Whom {
    /// The list as this co knows it: one of a kind a later co wrote is left out.
    fn known<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<Whom>, D::Error> {
        let listed: Vec<Lenient<Whom>> = Vec::deserialize(deserializer)?;
        Ok(listed
            .into_iter()
            .filter_map(Lenient::into_option)
            .collect())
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
    /// The ask that carries it there; the last one of a member for a question the owner has.
    pub ask: MessageId,
    /// Whom that ask went to, and whom they handed it on to, each of whom may answer until another role has it; nobody
    /// for a question the owner has.
    pub got: BTreeSet<String>,
    /// The item of the owner's list that asks it; none while a member has it.
    pub item: Option<u32>,
    /// The ask its asker sent, which the answer answers.
    pub first: MessageId,
    /// The advice of each member who passed it on, in order.
    pub advice: Vec<Advice>,
}

impl From<&Open> for Raised {
    fn from(open: &Open) -> Raised {
        Raised {
            id: RaisedId::Question(open.question.id),
            to: open.to.clone(),
            since: open.since,
            blocks: open.question.blocks,
            stands: Stands::Open {
                asker: open.question.asker.clone(),
                what: open.question.what.clone(),
                beside: open.question.texts(),
            },
        }
    }
}

/// An answer of the owner's that is no decision yet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Undecided {
    /// The question.
    pub id: QuestionId,
    /// What it was asked for.
    pub about: About,
    /// The word that answers it.
    pub word: WordId,
    /// The item of the owner's list that asked it.
    pub item: Option<u32>,
    /// The line it settles.
    pub settles: String,
    /// The decision it replaces.
    pub replaces: Option<DecisionId>,
    /// Whether it is one of the answers that the question offered.
    pub chosen: bool,
    /// The difference from an order that the question puts.
    pub difference: Option<DifferenceId>,
    /// When it was given.
    pub at: At,
}

/// What stays of a question once it ended.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Past {
    /// How it ended.
    ended: Ended,
    /// What it was asked for.
    about: About,
    /// Whom it waited on last, since when and until when, and whether it blocked.
    raised: Raised,
}

/// Every question the log holds.
#[derive(Debug, Default)]
pub struct Questions {
    open: BTreeMap<QuestionId, Open>,
    past: BTreeMap<QuestionId, Past>,
    /// The ended ones whose item is still on the owner's list, as they wait there.
    on_items: BTreeMap<QuestionId, Raised>,
    /// The question that each item asked which is off the list.
    asked_on: BTreeMap<u32, QuestionId>,
    undecided: BTreeMap<QuestionId, Undecided>,
    /// The newest question about each difference from an order.
    on_difference: BTreeMap<DifferenceId, QuestionId>,
    last: Option<QuestionId>,
    changes: u64,
}

impl Questions {
    pub(crate) fn asked(&mut self, asked: &Asked) {
        let Asked { question, to, ask } = asked;
        self.changes += 1;
        self.last = self.last.max(Some(question.id));
        if let Some(difference) = question.difference {
            self.on_difference.insert(difference, question.id);
        }
        self.open.insert(
            question.id,
            Open {
                question: question.clone(),
                to: to.clone(),
                since: question.at,
                ask: *ask,
                got: BTreeSet::new(),
                item: None,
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
        open.got.clear();
        open.advice.push(Advice {
            by: passed.by.clone(),
            words: passed.advice.clone(),
        });
        self.changes += 1;
        Some(before)
    }

    /// Folds in that `members` got the ask which carries the question `id`.
    pub(crate) fn reached(
        &mut self,
        id: QuestionId,
        members: impl IntoIterator<Item = String>,
    ) {
        if let Some(open) = self.open.get_mut(&id) {
            open.got.extend(members);
        }
    }

    /// Folds `put` in; the ask that carried the question until then.
    pub(crate) fn put_to_owner(&mut self, put: &PutToOwner) -> Option<MessageId> {
        let open = self.open.get_mut(&put.id)?;
        OWNER_WORD.clone_into(&mut open.to);
        open.since = put.at;
        open.item = Some(put.item);
        open.got.clear();
        open.advice.push(Advice {
            by: put.by.clone(),
            words: put.advice.clone(),
        });
        self.changes += 1;
        Some(open.ask)
    }

    /// Folds `decided` in.
    pub(crate) fn decided(&mut self, decided: &Decided) {
        self.undecided.remove(&decided.id);
    }

    /// The answers of the owner's that are no decision yet, in the order asked.
    pub fn undecided(&self) -> impl Iterator<Item = &Undecided> {
        self.undecided.values()
    }

    /// The open question that item `n` of the owner's list asks.
    pub fn on_item(&self, n: u32) -> Option<&Open> {
        self.open.values().find(|open| open.item == Some(n))
    }

    /// What the question is about that item `n` of the owner's list asks or asked, whether it ended or not.
    pub fn about_item(&self, n: u32) -> Option<&About> {
        let ended = || Some(&self.past.get(self.asked_on.get(&n)?)?.about);
        let open = self.on_item(n).map(|open| &open.question.about);
        open.or_else(ended)
    }

    /// Folds `ended` in; the ask that carried the question until then.
    pub(crate) fn end(&mut self, ended: &Ended) -> Option<MessageId> {
        let open = self.open.remove(&ended.id)?;
        self.changes += 1;
        let raised = Raised {
            stands: Stands::Ended(ended.at),
            ..Raised::from(&open)
        };
        if ended.item.is_some() {
            let waiting = Raised {
                to: OWNER_WORD.to_owned(),
                since: ended.at,
                ..Raised::from(&open)
            };
            self.on_items.insert(ended.id, waiting);
        }
        if let Some(n) = open.item {
            self.asked_on.insert(n, ended.id);
        }
        let past = Past {
            ended: ended.clone(),
            about: open.question.about.clone(),
            raised,
        };
        self.past.insert(ended.id, past);
        if let How::Owner {
            word,
            settles: Some(settles),
            replaces,
            chose,
            ..
        } = &ended.how
        {
            let undecided = Undecided {
                id: ended.id,
                about: open.question.about,
                item: open.item,
                word: *word,
                settles: settles.clone(),
                replaces: *replaces,
                chosen: chose.is_some(),
                difference: open.question.difference,
                at: ended.at,
            };
            self.undecided.insert(ended.id, undecided);
        }
        Some(open.ask)
    }

    /// Folds in that item `n` left the owner's list: what ended with it waits no more.
    pub(crate) fn item_left(&mut self, n: u32) {
        let Questions { on_items, past, .. } = self;
        let before = on_items.len();
        on_items
            .retain(|id, _| past.get(id).is_none_or(|past| past.ended.item != Some(n)));
        if on_items.len() != before {
            self.changes += 1;
        }
    }

    /// How `past` was answered: one that ended with an item, as the question of that item was.
    fn answer(&self, past: &Past) -> Answer {
        let Some(n) = past.ended.item else {
            return past.ended.how.answer();
        };
        let asked = self.asked_on.get(&n).and_then(|id| self.past.get(id));
        asked.map_or(Answer::Wordless, |asked| asked.ended.how.answer())
    }

    /// The newest question about each difference, ended or not.
    pub fn on_differences(&self) -> impl Iterator<Item = (DifferenceId, QuestionId)> {
        self.on_difference.iter().map(|(of, id)| (*of, *id))
    }

    /// The newest question about `difference`, unless it was taken back.
    pub fn about_difference(&self, difference: DifferenceId) -> Option<QuestionId> {
        let id = self.on_difference.get(&difference)?;
        let is_back = self
            .past
            .get(id)
            .is_some_and(|past| self.answer(past) == Answer::TakenBack);
        (!is_back).then_some(*id)
    }

    /// How `difference` stands with the owner, by the newest question about it.
    pub fn stands(&self, difference: DifferenceId) -> DifferenceState {
        let Some(id) = self.about_difference(difference) else {
            return DifferenceState::NotAsked;
        };
        let past = self
            .past
            .get(&id)
            .filter(|_| !self.on_items.contains_key(&id));
        match past.map(|past| self.answer(past)) {
            None => DifferenceState::Waits,
            Some(answer) if answer.is_plainly(Answer::YES) => DifferenceState::Agreed,
            Some(_) => DifferenceState::Refused,
        }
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
        self.past.get(&id).map(|past| &past.ended)
    }

    /// How many questions are over, answered or taken back: one that ended with an item once that left the owner's list.
    /// Whoever waits for this to rise looks at what the answers let go on.
    pub fn ends(&self) -> usize {
        self.past.len() - self.on_items.len()
    }

    /// How often what [`Questions::of`] tells of some task changed.
    pub fn changes(&self) -> u64 {
        self.changes
    }

    /// The questions of `tasks`, the ended ones too, in the order asked. One that ended with an item is open while that
    /// is on the owner's list. How the differences stand is told of all, whatever `tasks` names: an order reaches over tasks.
    pub fn of(&self, tasks: &[TaskId]) -> TaskQuestions {
        let open = self
            .open
            .iter()
            .map(|(id, open)| (*id, &open.question.about.task, Raised::from(open)));
        let past = self.past.iter().map(|(id, past)| {
            (
                *id,
                &past.about.task,
                self.on_items.get(id).unwrap_or(&past.raised).clone(),
            )
        });
        let mut asked: Vec<_> = open
            .chain(past)
            .filter(|(_, task, _)| tasks.contains(task))
            .collect();
        asked.sort_unstable_by_key(|(id, ..)| *id);
        let answers = self
            .past
            .iter()
            .filter(|(id, past)| {
                tasks.contains(&past.about.task) && !self.on_items.contains_key(id)
            })
            .map(|(id, past)| (*id, self.answer(past)));
        let told: TaskQuestions = asked
            .into_iter()
            .map(|(_, task, raised)| (task.clone(), raised))
            .collect();
        let differences = self.on_difference.keys();
        told.answered(answers)
            .with_differences(differences.map(|id| (*id, self.stands(*id))).collect())
    }

    /// The open questions, in the order asked.
    pub fn open(&self) -> impl Iterator<Item = &Open> {
        self.open.values()
    }
}
