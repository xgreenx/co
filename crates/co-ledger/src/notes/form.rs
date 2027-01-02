//! A note as its writer gives it, and the checks before it enters the log.

use co_core::{
    Approvals,
    DecisionId,
    NoteId,
    Refusal,
    Refuses,
    Repo,
};
use serde::{
    Deserialize,
    Serialize,
};
use std::{
    fmt,
    str::FromStr,
};
use thiserror::Error;

use crate::decisions::point::sentences;

use super::place::{
    Place,
    Source,
};

/// A note as its writer gives it, before it has an id.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Form {
    /// What is shown.
    pub text: Text,
    /// When it is needed.
    pub needed: Needed,
    /// What a program would do instead; none when no program could.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub program: Option<Program>,
    /// What happened without it.
    pub without: Without,
    /// What says that it is true.
    pub source: Source,
    /// What it does to notes and facts we have.
    #[serde(default)]
    pub touches: Vec<Touch>,
    /// The roles it is for; every role when empty.
    #[serde(default)]
    pub roles: Vec<String>,
    /// The repositories it is for; every one when empty.
    #[serde(default)]
    pub repositories: Vec<String>,
    /// Where its writer worked when it learned it, a repository or a folder; shown
    /// beside the note, and decides nothing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub learned_in: Option<String>,
}

/// A form without a credential and with no field empty: the one form [`super::Notes::add`] takes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Checked(Form);

/// The text of a note, trimmed: at least one character and, in a note written now, at
/// most [`Text::LONGEST`]. One in the
/// log reads at any length, so a changed limit hides no note.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Text(String);

/// A text no note shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
pub enum TextError {
    /// It is empty.
    #[error("a note needs its text")]
    Empty,
    /// It is too long.
    #[error("a note's text has at most {longest} characters; this one has {0}", longest = Text::LONGEST)]
    Long(usize),
    /// It holds a control character, a line break too: what follows one could look like a message of its own.
    #[error("a note's text is one line, without a control character")]
    Control,
}

impl Refuses for TextError {}

/// What a program would do so that nobody needs the note.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Program {
    /// The command it acts on, a program and its subcommand: `git push`.
    pub command: String,
    /// What it does, in one sentence.
    pub does: String,
}

/// When a note is needed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Needed {
    /// At an event a program sees.
    Event(Event),
    /// At what its writer, or its reader, says in words: a search by meaning and a question find it.
    Topic(Topic),
}

/// An event in a session. Words are plain: case does not count, and any space is any other.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Event {
    /// What happens.
    pub on: On,
    /// The words it holds: of each entry one form.
    pub has: Vec<AnyOf>,
    /// The words it holds none of.
    #[serde(default)]
    pub lacks: Vec<String>,
    /// The words the answered command held, of each entry one form; empty for every other event.
    #[serde(default)]
    pub command: Vec<AnyOf>,
    /// Where it happened.
    pub seen: Shown,
}

/// Where an event happened, or why its writer can't show it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Shown {
    /// It happened here.
    At(Place),
    /// Its writer can't show it.
    Unshown {
        /// Why.
        why: String,
    },
}

/// The forms one thing is written in, at least one: `ghcr.io/x` or `ghcr.io/y`.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "Vec<String>", into = "Vec<String>")]
pub struct AnyOf(Vec<String>);

/// A list without a form.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
#[error("a word needs at least one form")]
pub struct NoForm;

/// What happens in a session.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum On {
    /// A call answered; one that failed or was refused did too.
    Answer,
    /// A file was written or edited: its path.
    Written,
    /// A file that was not there was written: its path.
    Created,
    /// A company message or a person's prompt came.
    Message,
    /// A call was made: its command, or the tool's name and its path.
    Call,
}

impl On {
    /// What a step holds when such an event can happen at it.
    pub fn what(self) -> &'static str {
        match self {
            On::Answer => "answer",
            On::Written => "written file",
            On::Created => "new file",
            On::Message => "message",
            On::Call => "call",
        }
    }
}

/// A question under a topic of the list a session starts with.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Topic {
    /// The topic.
    pub topic: String,
    /// The question the note answers.
    pub question: String,
}

/// What a member said later of a note's moment.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub(crate) enum NoteMoment {
    /// This event brings it.
    Event(Event),
    /// Why no program sees it: only in notes of before, which a question alone finds.
    Unseen {
        /// Why.
        why: String,
    },
}

/// What happened without a note.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Without {
    /// Something went wrong.
    Harm(Place),
    /// A search took long.
    Steps {
        /// Its first step.
        first: Place,
        /// Its last.
        last: Place,
        /// How many steps it took.
        count: u32,
    },
    /// The owner says so.
    Said {
        /// The decision.
        id: DecisionId,
    },
    /// Its writer can't show it.
    Unshown {
        /// Why.
        why: String,
    },
}

/// What a note does to something we have.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Touch {
    /// What it does.
    pub how: How,
    /// To what.
    pub what: Known,
}

/// What a note does to an older one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum How {
    /// It adds to it.
    Extends,
    /// It takes its place.
    Replaces,
}

/// A note, `N-0001`, or a fact of the memory store, `F1`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub enum Known {
    /// A note.
    Note(NoteId),
    /// A fact.
    Fact(u32),
}

/// A text that names no note and no fact.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[error("{0:?} is no note N-… and no fact F…")]
pub struct KnownError(String);

impl Form {
    /// The notes it ends once it is live.
    pub fn replaced(&self) -> impl Iterator<Item = NoteId> {
        self.touches.iter().filter_map(|touch| match touch {
            Touch {
                how: How::Replaces,
                what: Known::Note(old),
            } => Some(*old),
            _ => None,
        })
    }

    /// The form with nothing missing and no credential of `approvals` in it. A refusal names a field, never its words.
    pub fn checked(self, approvals: &Approvals) -> Result<Checked, Refusal> {
        if let Some(field) = self.missing() {
            return Err(Refusal::new(format!("the note's `{field}` is empty")));
        }
        self.text.0.parse::<Text>()?;
        refuse_secret(self.texts(), approvals)?;
        if let Needed::Event(event) = &self.needed
            && event.on != On::Answer
            && !event.command.is_empty()
        {
            return Err(Refusal::new("`command` goes with `on: answer` alone"));
        }
        Ok(Checked(self))
    }

    /// The first field that is empty, or holds an empty text.
    fn missing(&self) -> Option<&'static str> {
        let has_none =
            matches!(&self.needed, Needed::Event(event) if event.has.is_empty());
        let no_steps = matches!(self.without, Without::Steps { count: 0, .. });
        self.fields()
            .into_iter()
            .find(|(field, texts)| {
                texts.iter().any(|text| text.trim().is_empty())
                    || (*field == "needed" && has_none)
                    || (*field == "without" && no_steps)
            })
            .map(|(field, _)| field)
    }

    /// All that the form names: its texts, and the ids and links it rests on.
    pub fn names(&self) -> Vec<String> {
        let texts = self.texts().into_iter().map(str::to_owned);
        let said = match &self.without {
            Without::Said { id } => Some(id.to_string()),
            _ => None,
        };
        texts.chain(self.source.link()).chain(said).collect()
    }

    /// The repositories it is for, was learned in and rests on, as far as they read as one: a bare `#7` in its texts is
    /// a pull request of one of them.
    pub fn repos(&self) -> Vec<Repo> {
        let named = self.repositories.iter().chain(&self.learned_in);
        let source = self.source.repo().cloned();
        named
            .filter_map(|repo| repo.parse().ok())
            .chain(source)
            .collect()
    }

    /// Every text of the form.
    fn texts(&self) -> Vec<&str> {
        self.fields()
            .into_iter()
            .flat_map(|(_, texts)| texts)
            .collect()
    }

    /// Each field that holds texts, by its name.
    fn fields(&self) -> [(&'static str, Vec<&str>); 8] {
        [
            ("text", vec![&self.text.0]),
            ("needed", self.needed.texts()),
            (
                "program",
                self.program
                    .iter()
                    .flat_map(|Program { command, does }| [command, does])
                    .map(String::as_str)
                    .collect(),
            ),
            ("without", self.without.texts()),
            ("source", self.source.texts()),
            ("roles", self.roles.iter().map(String::as_str).collect()),
            (
                "repositories",
                self.repositories.iter().map(String::as_str).collect(),
            ),
            (
                "learned in",
                self.learned_in.iter().map(String::as_str).collect(),
            ),
        ]
    }
}

impl From<Checked> for Form {
    fn from(Checked(form): Checked) -> Form {
        form
    }
}

impl Needed {
    /// Its topic; none for an event.
    pub fn topic(&self) -> Option<&Topic> {
        match self {
            Needed::Topic(topic) => Some(topic),
            Needed::Event(_) => None,
        }
    }

    fn texts(&self) -> Vec<&str> {
        match self {
            Needed::Event(event) => event.texts(),
            Needed::Topic(Topic { topic, question }) => vec![topic, question],
        }
    }
}

impl Event {
    /// Refuses one without words, a command beside another event than an answer, an empty text and a credential that
    /// `approvals` names.
    pub(crate) fn check(&self, approvals: &Approvals) -> Result<(), Refusal> {
        if self.has.is_empty() {
            return Err(Refusal::new("an event needs the words that stand in it"));
        }
        if self.on != On::Answer && !self.command.is_empty() {
            return Err(Refusal::new("`command` goes with `on: answer` alone"));
        }
        let texts = self.texts();
        if texts.iter().any(|text| text.trim().is_empty()) {
            return Err(Refusal::new("a note's moment holds no empty text"));
        }
        refuse_secret(texts, approvals)
    }

    /// Every text of it, the line where it was seen too.
    pub fn texts(&self) -> Vec<&str> {
        let forms = self.has.iter().chain(&self.command).flat_map(AnyOf::forms);
        let words = forms.chain(&self.lacks).map(String::as_str);
        words.chain(self.seen.texts()).collect()
    }
}

impl Topic {
    /// The topic of a note whose writer says in a sentence when it matters.
    const WHEN: &str = "When";

    /// Whether it is a writer's sentence, and no subject that members ask about.
    pub fn is_when(&self) -> bool {
        self.topic == Topic::WHEN
    }

    /// What a note is needed at by `sentence`, its writer's.
    pub fn when(sentence: &str) -> Topic {
        Topic {
            topic: Topic::WHEN.to_owned(),
            question: sentence.to_owned(),
        }
    }

    /// Refuses a topic with an empty text or a credential `approvals` names.
    pub(crate) fn check(&self, approvals: &Approvals) -> Result<(), Refusal> {
        let texts = [self.topic.as_str(), &self.question];
        if texts.iter().any(|text| text.trim().is_empty()) {
            return Err(Refusal::new("a note's topic needs its name and a question"));
        }
        refuse_secret(texts, approvals)
    }
}

impl AnyOf {
    /// The forms, in the order given.
    pub fn forms(&self) -> &[String] {
        &self.0
    }
}

impl TryFrom<Vec<String>> for AnyOf {
    type Error = NoForm;

    fn try_from(forms: Vec<String>) -> Result<Self, Self::Error> {
        match forms.is_empty() {
            true => Err(NoForm),
            false => Ok(AnyOf(forms)),
        }
    }
}

impl From<AnyOf> for Vec<String> {
    fn from(AnyOf(forms): AnyOf) -> Vec<String> {
        forms
    }
}

impl Shown {
    fn texts(&self) -> Vec<&str> {
        match self {
            Shown::At(place) => place.texts(),
            Shown::Unshown { why } => vec![why],
        }
    }
}

impl Without {
    fn texts(&self) -> Vec<&str> {
        match self {
            Without::Harm(place) => place.texts(),
            Without::Steps { first, last, .. } => [first.texts(), last.texts()].concat(),
            Without::Said { .. } => Vec::new(),
            Without::Unshown { why } => vec![why],
        }
    }
}

impl Text {
    /// The most characters a note shows.
    pub const LONGEST: usize = 400;

    /// Its first sentence, by which a list names the note.
    pub fn first_sentence(&self) -> &str {
        sentences(&self.0)
            .next()
            .map_or(&*self.0, |first| &self.0[first])
    }
}

impl FromStr for Text {
    type Err = TextError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let text = text.trim();
        if text.contains(|c: char| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}'))
        {
            return Err(TextError::Control);
        }
        match text.chars().count() {
            0 => Err(TextError::Empty),
            long if long > Text::LONGEST => Err(TextError::Long(long)),
            _ => Ok(Text(text.to_owned())),
        }
    }
}

impl fmt::Display for Text {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

co_core::named!(How);

impl fmt::Display for Known {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Known::Note(id) => write!(f, "{id}"),
            Known::Fact(id) => write!(f, "F{id}"),
        }
    }
}

impl FromStr for Known {
    type Err = KnownError;

    /// Only the form co writes reads, so each writes back as it was read.
    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let known = match text.strip_prefix('F') {
            Some(number) => number.parse().ok().map(Known::Fact),
            None => text.parse().ok().map(Known::Note),
        };
        known
            .filter(|known| known.to_string() == text)
            .ok_or_else(|| KnownError(text.to_owned()))
    }
}

co_core::as_text!(Known);

/// Refuses `texts` when one holds a credential `approvals` names.
pub fn refuse_secret<'a>(
    texts: impl IntoIterator<Item = &'a str>,
    approvals: &Approvals,
) -> Result<(), Refusal> {
    match texts
        .into_iter()
        .find_map(|text| approvals.note_secret(text))
    {
        None => Ok(()),
        Some(leak) => Err(Refusal::new(format!(
            "the note holds a credential ({leak}): say where it is kept, never the value"
        ))),
    }
}
