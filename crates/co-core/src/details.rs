//! All the owner needs to decide on what waits for them: the task and its step, the situation, what to do and what
//! follows, what it takes, how it is undone, and what stands still until then.

use std::collections::BTreeSet;
use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Deserializer, Serialize};

use crate::{DecisionId, Fold as _, Lenient, MemberName, OneLine as _, PullRequestRef, Refuses, TaskId, TooLong};

/// What the owner reads of an item that waits for them, whole.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Details {
    /// The task it belongs to; none for one of the whole company.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<TaskId>,
    /// Where the task stands.
    pub step: String,
    /// The situation.
    pub why: String,
    /// What the owner does, one entry a click.
    pub act: Vec<String>,
    /// Why the manager advises it.
    pub because: String,
    /// The answers the owner can give, each with what follows it: two or more, the recommended one among them.
    pub choices: Vec<Choice>,
    /// What it takes of the owner, in presses, pages or minutes.
    pub takes: String,
    /// Until when an answer helps, or that there is no hurry; none on an item older than this field.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<String>,
    /// How it is taken back, or that it can't be.
    pub undo: String,
    /// What stands still until the owner answers.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub holds: Vec<Hold>,
    /// What makes it the owner's to decide; none where a manager put it to the owner, or where a later co wrote what this
    /// one does not know.
    #[serde(default, deserialize_with = "His::known", skip_serializing_if = "Option::is_none")]
    pub his: Option<His>,
}

/// What makes a question the owner's to decide, so that it goes to the owner without a manager in between.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum His {
    /// Its topic, which the routing gives the owner.
    Topic(String),
    /// A decision that keeps it for the owner.
    Decision(DecisionId),
    /// Its act, which the merge table leaves to the owner for this reason.
    Act(String),
}

impl His {
    fn known<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<His>, D::Error> {
        Lenient::deserialize(deserializer).map(Lenient::into_option)
    }
}

/// What may make the owner ask back about whole details.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Hint {
    /// The step of this place, from 1, asks to read, open or approve, and no step has given a link by then.
    #[error("step {0} says to read, open or approve something: give its link there")]
    Unlinked(usize),
    /// The steps link this many pull requests, and one answer is for all of them.
    #[error("the steps link {0} pull requests: one answer is for all of them, so give each its own item")]
    Several(usize),
    /// A text sends the owner to the chat for a reason.
    #[error("a text points to the chat: say it here in full")]
    Elsewhere,
}

impl Details {
    /// Each text they hold: what a member wrote, and each task, row and member they name.
    pub fn texts(&self) -> impl Iterator<Item = &str> {
        // Every field is named: a new one does not build before its texts are here.
        let Details {
            task,
            step,
            why,
            act,
            because,
            choices,
            takes,
            by,
            undo,
            holds,
            his,
        } = self;
        let topic = his.iter().filter_map(|his| match his {
            His::Topic(text) | His::Act(text) => Some(text.as_str()),
            His::Decision(_) => None,
        });
        let written = [step, why, because, takes, undo].into_iter().chain(by).chain(act);
        let choices = choices.iter();
        task.iter()
            .map(TaskId::as_str)
            .chain(written.map(String::as_str))
            .chain(choices.flat_map(|choice| [choice.say.as_str(), &choice.then]))
            .chain(holds.iter().flat_map(Hold::texts))
            .chain(topic)
    }

    /// What may make the owner ask back.
    pub fn hints(&self) -> Vec<Hint> {
        let asks = |step: &str| {
            let step = step.fold();
            let mut words = step.split(|c: char| !c.is_alphanumeric());
            words.any(|word| ["read", "open", "approve"].contains(&word))
        };
        let steps = (1..).zip(&self.act).take_while(|(_, step)| !step.contains("https://"));
        let unlinked = steps.filter(|(_, step)| asks(step)).map(|(n, _)| Hint::Unlinked(n));
        let linked: BTreeSet<String> = self
            .act
            .iter()
            .flat_map(|step| PullRequestRef::linked(step))
            .map(|pr| pr.to_string())
            .collect();
        let said = [&self.step, &self.why, &self.because].into_iter();
        let mut said = said.chain(self.choices.iter().map(|choice| &choice.then));
        let elsewhere = said.any(|text| text.fold().contains("in the chat"));
        unlinked
            .chain((linked.len() > 1).then_some(Hint::Several(linked.len())))
            .chain(elsewhere.then_some(Hint::Elsewhere))
            .collect()
    }
}

/// An answer the owner can give, in a word or a few: `yes`, `no`, `the second draft`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Say(String);

impl Say {
    /// The most characters it has.
    pub const LONGEST: usize = 40;

    /// The one answer to an act that is no choice.
    pub fn done() -> Say {
        Say("done".to_owned())
    }

    /// Whether it is [`Say::done`].
    pub fn is_done(&self) -> bool {
        *self == Say::done()
    }

    /// The answer's words.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Whether `text`, as somebody typed it, gives this answer: a phone's capital and a full stop make no other one.
    pub fn is_given_by(&self, text: &str) -> bool {
        let text = text.trim();
        self.0 == text || self.0.to_lowercase() == text.trim_end_matches('.').to_lowercase()
    }

    /// Whether it is a plain `yes` or `no`.
    pub fn is_yes_or_no(&self) -> bool {
        matches!(self.as_str(), "yes" | "no")
    }
}

/// A text that is no answer to choose.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{0:?} is no answer to choose: one line of 1 to {max} characters without a colon", max = Say::LONGEST)]
pub struct SayError(String);

impl Refuses for SayError {}

impl FromStr for Say {
    type Err = SayError;

    fn from_str(text: &str) -> Result<Say, SayError> {
        let said = text.trim();
        let long = said.chars().count() > Say::LONGEST;
        match said.is_empty() || long || said.contains(':') || !said.is_one_line() {
            true => Err(SayError(text.to_owned())),
            false => Ok(Say(said.to_owned())),
        }
    }
}

crate::as_text!(Say);

impl fmt::Display for Say {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// One answer the owner can give and what follows it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Choice {
    /// The answer.
    pub say: Say,
    /// What follows it.
    pub then: String,
    /// The decision it replaces.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replaces: Option<DecisionId>,
}

/// A text that gives no answer with what follows it.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ChoiceError {
    /// No colon, or nothing after it.
    #[error("{0:?} does not say what follows the answer: write it as `yes: the menu goes live`")]
    Then(String),
    /// The answer before the colon is none.
    #[error(transparent)]
    Say(#[from] SayError),
    /// Something else than a decision's id where one goes.
    #[error("{0:?} is no decision to replace: write it as `yes (replaces P-0001): the menu goes live`")]
    Replaces(String),
}

impl FromStr for Choice {
    type Err = ChoiceError;

    fn from_str(text: &str) -> Result<Choice, ChoiceError> {
        let (say, then) = text
            .split_once(':')
            .map(|(say, then)| (say, then.trim()))
            .filter(|(_, then)| !then.is_empty())
            .ok_or_else(|| ChoiceError::Then(text.to_owned()))?;
        let replaced = say
            .trim_end()
            .strip_suffix(')')
            .and_then(|say| say.rsplit_once("(replaces "));
        let (say, replaces) = match replaced {
            Some((say, id)) => {
                let id = id.trim().parse().map_err(|_| ChoiceError::Replaces(id.to_owned()))?;
                (say, Some(id))
            }
            None => (say, None),
        };
        Ok(Choice {
            say: say.trim_end().parse()?,
            then: then.to_owned(),
            replaces,
        })
    }
}

impl Choice {
    /// The one answer to an act that is no choice.
    pub fn done() -> Choice {
        Choice {
            say: Say::done(),
            then: "it leaves your list".to_owned(),
            replaces: None,
        }
    }

    /// Refused unless `choices` are [`Choice::done`] alone, or two answers or more, each given once, `recommended` among
    /// them.
    pub fn offered(choices: &[Choice], recommended: &Say) -> Result<(), DraftError> {
        let mut said: Vec<&str> = choices.iter().map(|choice| choice.say.as_str()).collect();
        said.sort_unstable();
        let given = said.len();
        said.dedup();
        let done = matches!(choices, [only] if only.say.is_done());
        if (given < 2 && !done) || said.len() < given {
            return Err(DraftError::Choices);
        }
        match said.contains(&recommended.as_str()) {
            true => Ok(()),
            false => Err(DraftError::Recommended(recommended.to_string(), said.join(", "))),
        }
    }
}

impl fmt::Display for Choice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.say.fmt(f)?;
        if let Some(older) = self.replaces {
            write!(f, " (replaces {older})")?;
        }
        write!(f, ": {}", self.then)
    }
}

/// What stands still until the owner answers.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Hold {
    /// A member.
    Member(MemberName),
    /// A row of a task's plan.
    Row {
        /// The task.
        task: TaskId,
        /// The row's name.
        row: String,
    },
    /// Another item on the owner's list, by its number.
    Wait(u32),
}

/// A text that names none of what can stand still.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{0:?} is no member, such as `ada`, no task's row, such as `T-0001/Menu`, and no item's number")]
pub struct HoldError(String);

impl FromStr for Hold {
    type Err = HoldError;

    fn from_str(text: &str) -> Result<Hold, HoldError> {
        let refused = || HoldError(text.to_owned());
        if let Ok(n) = text.parse() {
            return Ok(Hold::Wait(n));
        }
        match text.split_once('/') {
            Some((task, row)) if !row.is_empty() && !row.contains(char::is_whitespace) => Ok(Hold::Row {
                task: task.parse().map_err(|_| refused())?,
                row: row.to_owned(),
            }),
            None if text.parse::<TaskId>().is_err() => text.parse().map(Hold::Member).map_err(|_| refused()),
            _ => Err(refused()),
        }
    }
}

impl Hold {
    fn texts(&self) -> Vec<&str> {
        match self {
            Hold::Member(name) => vec![name.as_str()],
            Hold::Row { task, row } => vec![task.as_str(), row],
            Hold::Wait(_) => Vec::new(),
        }
    }
}

impl fmt::Display for Hold {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Hold::Member(name) => name.fmt(f),
            Hold::Row { task, row } => write!(f, "{task}/{row}"),
            Hold::Wait(n) => write!(f, "item {n}"),
        }
    }
}

/// Whether an item belongs to a task: its id, or `none`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Belongs {
    /// To this one.
    Task(TaskId),
    /// To none.
    None,
}

impl FromStr for Belongs {
    type Err = <TaskId as FromStr>::Err;

    fn from_str(text: &str) -> Result<Belongs, Self::Err> {
        match text {
            "none" => Ok(Belongs::None),
            id => id.parse().map(Belongs::Task),
        }
    }
}

impl From<Belongs> for Option<TaskId> {
    fn from(belongs: Belongs) -> Option<TaskId> {
        match belongs {
            Belongs::Task(id) => Some(id),
            Belongs::None => None,
        }
    }
}

/// [`Details`] as a command gives them: each one it leaves out is none.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Draft {
    /// [`Details::task`].
    pub task: Option<Belongs>,
    /// [`Details::step`].
    pub step: Option<String>,
    /// [`Details::why`].
    pub why: Option<String>,
    /// [`Details::act`].
    pub act: Option<Vec<String>>,
    /// [`Details::because`].
    pub because: Option<String>,
    /// [`Details::choices`].
    pub choices: Option<Vec<Choice>>,
    /// [`Details::takes`].
    pub takes: Option<String>,
    /// [`Details::by`].
    pub by: Option<String>,
    /// [`Details::undo`].
    pub undo: Option<String>,
    /// [`Details::holds`]; an empty one takes the held ones away.
    pub holds: Option<Vec<Hold>>,
}

/// Why a draft gives no whole details.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum DraftError {
    /// Every detail it leaves out, by its option.
    #[error("the owner needs more to decide, and nothing was recorded; add {}", .0.join(", "))]
    Missing(Vec<&'static str>),
    /// A text of more than one line.
    #[error("each text of an item is one line: say it in a sentence or two, and give `--act` once a click")]
    Lines,
    /// A text longer than the owner reads at once.
    #[error(transparent)]
    Long(#[from] TooLong),
    /// Fewer than two answers, or one given twice.
    #[error("the owner chooses between two answers or more, each given once: `--choice \"yes: …\" --choice \"no: …\"`")]
    Choices,
    /// The recommended answer is none of them.
    #[error("the recommended answer {0:?} is none of the choices: {1}")]
    Recommended(String, String),
    /// A choice replaces a decision where the answer becomes none.
    #[error("a choice replaces {0}, and only the answer to a question becomes a decision: ask it with `co ask`")]
    Replaces(DecisionId),
}

impl Refuses for DraftError {}

/// The details found missing so far, by their options.
#[derive(Default)]
struct Missing(Vec<&'static str>);

impl Missing {
    /// `value`, or `option` noted as missing.
    fn unless<T>(&mut self, option: &'static str, value: Option<T>) -> Option<T> {
        if value.is_none() {
            self.0.push(option);
        }
        value
    }

    /// The text given, else the held one; a blank one is missing.
    fn text(&mut self, option: &'static str, given: Option<String>, held: Option<&String>) -> Option<String> {
        let text = given.map_or_else(|| held.cloned(), |given| Some(given.trim().to_owned()));
        self.unless(option, text.filter(|text| !text.is_empty()))
    }
}

impl Draft {
    /// Refused where one of its choices replaces a decision and none of `held` does: only the answer to a question is
    /// recorded as a decision.
    pub fn decides_nothing(&self, held: Option<&Details>) -> Result<(), DraftError> {
        let known = held.into_iter().flat_map(|held| &held.choices);
        let known: Vec<DecisionId> = known.filter_map(|choice| choice.replaces).collect();
        let mut replaced = self.choices.iter().flatten().filter_map(|choice| choice.replaces);
        match replaced.find(|id| !known.contains(id)) {
            Some(id) => Err(DraftError::Replaces(id)),
            None => Ok(()),
        }
    }

    /// Each text it gives.
    pub fn texts(&self) -> impl Iterator<Item = &str> {
        [&self.step, &self.why, &self.because, &self.takes, &self.by, &self.undo]
            .into_iter()
            .flatten()
            .chain(self.act.iter().flatten())
            .map(String::as_str)
            .chain(
                self.choices
                    .iter()
                    .flatten()
                    .flat_map(|choice| [choice.say.as_str(), &choice.then]),
            )
            .chain(self.holds.iter().flatten().filter_map(|hold| match hold {
                Hold::Row { row, .. } => Some(row.as_str()),
                Hold::Member(_) | Hold::Wait(_) => None,
            }))
    }

    /// The number of each other item it says stands still.
    pub fn held_items(&self) -> impl Iterator<Item = u32> {
        self.holds.iter().flatten().filter_map(|hold| match hold {
            Hold::Wait(n) => Some(*n),
            Hold::Member(_) | Hold::Row { .. } => None,
        })
    }

    /// Each member it says stands still.
    pub fn held_members(&self) -> impl Iterator<Item = &MemberName> {
        self.holds.iter().flatten().filter_map(|hold| match hold {
            Hold::Member(name) => Some(name),
            Hold::Row { .. } | Hold::Wait(_) => None,
        })
    }

    /// The details it gives, and `held`'s where it gives none; refused unless they are whole, with every one still
    /// missing, unless each text is one line and not too long, and unless `recommended` is one of the choices.
    pub fn over(self, held: Option<&Details>, recommended: &Say) -> Result<Details, DraftError> {
        if self.texts().any(|text| !text.trim().is_one_line()) {
            return Err(DraftError::Lines);
        }
        self.texts().try_for_each(TooLong::check)?;
        let mut missing = Missing::default();
        let task = self
            .task
            .map(Option::from)
            .or_else(|| held.map(|held| held.task.clone()));
        let task = missing.unless("--task", task);
        let step = missing.text("--step", self.step, held.map(|held| &held.step));
        let why = missing.text("--why", self.why, held.map(|held| &held.why));
        let act = self.act.or_else(|| held.map(|held| held.act.clone()));
        let act = act.map(|act| act.iter().map(|click| click.trim().to_owned()).collect::<Vec<_>>());
        let whole = |act: &Vec<String>| !act.is_empty() && act.iter().all(|click| !click.is_empty());
        let act = missing.unless("--act", act.filter(whole));
        let because = missing.text("--because", self.because, held.map(|held| &held.because));
        let choices = self.choices.or_else(|| held.map(|held| held.choices.clone()));
        let choices = missing.unless("--choice", choices.filter(|choices| !choices.is_empty()));
        let takes = missing.text("--takes", self.takes, held.map(|held| &held.takes));
        let by = missing.text("--by", self.by, held.and_then(|held| held.by.as_ref()));
        let undo = missing.text("--undo", self.undo, held.map(|held| &held.undo));
        let holds = self.holds.or_else(|| held.map(|held| held.holds.clone()));
        match (task, step, why, act, because, choices, takes, by, undo) {
            (
                Some(task),
                Some(step),
                Some(why),
                Some(act),
                Some(because),
                Some(choices),
                Some(takes),
                Some(by),
                Some(undo),
            ) => {
                Choice::offered(&choices, recommended)?;
                Ok(Details {
                    task,
                    step,
                    why,
                    act,
                    because,
                    choices,
                    takes,
                    by: Some(by),
                    undo,
                    holds: holds.unwrap_or_default(),
                    his: held.and_then(|held| held.his.clone()),
                })
            }
            _ => Err(DraftError::Missing(missing.0)),
        }
    }
}
