//! `answers.jsonl` in a task's folder: what the author of a pull request was asked at each head, what it answered, and
//! how a reviewer judged each answer. [`AnswerLog`] tells from it what is open at a head.

use std::collections::HashMap;
use std::fmt;

use co_core::{At, PullRequestRef, Sha, checked_text};
use co_ledger::LogError;
use co_store::log::TaskRow;
use co_store::task::{TaskFile, Tasks};
use serde::{Deserialize, Serialize};

use crate::outside::{CallId, CallKind, OutsideCall, QuestionName};

mod asking;
mod given;

pub use asking::{AskedAt, AskedOfAuthor, Ring, Weighed};
pub(crate) use given::Entry;
pub use given::{Given, GivenAnswers, GivenAnswersError, GivenGrounds};

/// The name of a set of questions.
#[derive(Clone, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(try_from = "String", into = "String")]
pub struct SetName(String);

checked_text!(
    SetName,
    |text| !text.is_empty() && text.bytes().all(|b| b.is_ascii_lowercase() || b == b'-'),
    String,
    |text| format!("a set's name is lower-case letters and `-`: {text:?}")
);

impl SetName {
    /// The set asked once for each call to another service.
    pub(crate) fn calls() -> SetName {
        SetName("calls".to_owned())
    }
}

/// A line of the file.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct AnswerRow {
    at: At,
    session: String,
    url: PullRequestRef,
    sha: Sha,
    #[serde(flatten)]
    body: RowBody,
}

impl TaskRow for AnswerRow {
    const FILE: TaskFile = TaskFile::Answers;
}

/// What a line records.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
enum RowBody {
    /// What the change at the head asks, once per head.
    Asked(AskedHere),
    /// The author's answers.
    Answered { answers: Vec<Answered> },
    /// An approve refused, and the questions it waits for.
    Refused(Waiting),
    /// The reviewer's judgements.
    Judged { judgements: Vec<Judged> },
    /// A kind of a later version.
    #[serde(other)]
    Unknown,
}

/// What a change asks at one head.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
struct AskedHere {
    points: Vec<AskedPoint>,
    /// The answers given before whose shown line stands no longer in its file.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    lost: Vec<Question>,
    /// The files GitHub gives no patch of, which nobody read.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    unread: Vec<String>,
}

/// One place of a change and the questions it is asked.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct AskedPoint {
    /// The set the questions are of.
    pub set: SetName,
    /// The place.
    pub place: AskedPlace,
    /// The questions.
    pub questions: Vec<QuestionName>,
}

/// The line a question is asked about, with its number at the head it was asked at.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct AskedPlace {
    /// The line, whichever number it has.
    #[serde(flatten)]
    pub id: CallId,
    /// What it calls.
    pub of: CallKind,
    /// Its number.
    pub line: usize,
}

impl From<OutsideCall> for AskedPlace {
    fn from(OutsideCall { id, kind, line }: OutsideCall) -> AskedPlace {
        AskedPlace { id, of: kind, line }
    }
}

impl fmt::Display for AskedPlace {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{} `{}` ({})", self.id.file, self.line, self.id.text, self.of)
    }
}

/// A question about one place, which it stays as long as the place is found by its text.
#[derive(Clone, Debug, Deserialize, Eq, Hash, PartialEq, Serialize)]
struct Question {
    set: SetName,
    place: CallId,
    question: QuestionName,
}

/// An answer to one question.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
struct Answered {
    #[serde(flatten)]
    to: Question,
    #[serde(flatten)]
    grounds: Grounds,
    /// The commit it led to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    mended: Option<Sha>,
}

/// What an answer rests on.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Grounds {
    /// The line that does what the question asks for, or a test of it.
    Shown {
        /// The line, found by its text at a later head.
        #[serde(flatten)]
        at: CallId,
        /// Its number when it was given.
        line: usize,
    },
    /// Why the question can't arise.
    Cannot(String),
}

impl fmt::Display for Grounds {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Grounds::Shown { at, line } => write!(f, "shown at {}:{line} `{}`", at.file, at.text),
            Grounds::Cannot(why) => write!(f, "cannot: {why:?}"),
        }
    }
}

/// How the reviewer judged one answer.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
struct Judged {
    #[serde(flatten)]
    of: Question,
    judgement: Judgement,
}

/// A reviewer's judgement of an answer.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Judgement {
    /// It holds.
    Held,
    /// It doesn't: the number of the review's finding that says so.
    Finding(usize),
}

/// What an approve waits for.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
enum Waiting {
    /// The author's answers to these.
    Unanswered(Vec<Question>),
    /// The reviewer's judgement of these.
    Unjudged(Vec<Question>),
}

/// How a question stands at a head.
#[derive(Clone, Debug, PartialEq)]
enum Standing {
    Open,
    Answered(Grounds),
    Judged,
}

/// The lines of one pull request, in the order they were written.
#[derive(Clone, Debug)]
struct AnswerLog(Vec<AnswerRow>);

impl AnswerLog {
    /// The lines on `pr` in the file of `task_id`, without a last line cut short.
    fn of(tasks: &(impl Tasks + ?Sized), task_id: &str, pr: &PullRequestRef) -> Result<AnswerLog, LogError> {
        let text = tasks.text(task_id, TaskFile::Answers)?;
        let whole = text.rfind('\n').map_or("", |end| &text[..end]);
        let mut rows = Vec::new();
        for (number, line) in (1..).zip(whole.lines()) {
            let row: AnswerRow = serde_json::from_str(line).map_err(|source| LogError::Unread {
                folder: TaskFile::Answers.name(),
                line: number,
                source,
            })?;
            if row.url == *pr {
                rows.push(row);
            }
        }
        Ok(AnswerLog(rows))
    }

    /// Each question with an answer that stands at `sha`, and whether it is judged. A new answer ends the judgement of
    /// the one before it; a finding speaks of the head it was found at alone.
    fn answers(&self, sha: &Sha) -> HashMap<&Question, (&Grounds, bool)> {
        let mut answers = HashMap::new();
        for row in &self.0 {
            match &row.body {
                RowBody::Asked(asked) => asked.lost.iter().for_each(|lost| {
                    answers.remove(lost);
                }),
                RowBody::Answered { answers: given } => {
                    answers.extend(given.iter().map(|answer| (&answer.to, (&answer.grounds, false))));
                }
                RowBody::Judged { judgements } => {
                    for judged in judgements {
                        if let Some((_, settled)) = answers.get_mut(&judged.of) {
                            *settled = judged.judgement == Judgement::Held || row.sha == *sha;
                        }
                    }
                }
                RowBody::Refused(_) | RowBody::Unknown => {}
            }
        }
        answers
    }

    /// What was asked at `sha`, with how each question stands; none where nobody asked there yet.
    fn at(&self, sha: &Sha) -> Option<AskedHead> {
        let asked = self.0.iter().rev().find_map(|row| match &row.body {
            RowBody::Asked(asked) if row.sha == *sha => Some(asked),
            _ => None,
        })?;
        let answers = self.answers(sha);
        let points = asked.points.iter().map(|point| {
            let stands = |name: &QuestionName| {
                let question = point.question(name);
                match answers.get(&question) {
                    None => (question, Standing::Open),
                    Some((_, true)) => (question, Standing::Judged),
                    Some((grounds, false)) => (question, Standing::Answered((*grounds).clone())),
                }
            };
            (point.place.clone(), point.questions.iter().map(stands).collect())
        });
        Some(AskedHead {
            points: points.collect(),
            unread: asked.unread.clone(),
        })
    }
}

impl AskedPoint {
    /// Its question `name`.
    fn question(&self, name: &QuestionName) -> Question {
        Question {
            set: self.set.clone(),
            place: self.place.id.clone(),
            question: name.clone(),
        }
    }
}

/// What a change is asked at one head, and how each question stands. A place's number is its order here, from 1.
#[derive(Clone, Debug)]
struct AskedHead {
    points: Vec<(AskedPlace, Vec<(Question, Standing)>)>,
    unread: Vec<String>,
}

impl AskedHead {
    /// The questions that stand as `stands` says.
    fn questions(&self, stands: impl Fn(&Standing) -> bool) -> Vec<Question> {
        let all = self.points.iter().flat_map(|(_, questions)| questions);
        all.filter(|(_, standing)| stands(standing))
            .map(|(question, _)| question.clone())
            .collect()
    }

    /// What an approve waits for: the author's answers first, then the reviewer's judgements; none where each is
    /// judged.
    fn waits(&self) -> Option<Waiting> {
        let unanswered = self.questions(|standing| *standing == Standing::Open);
        if !unanswered.is_empty() {
            return Some(Waiting::Unanswered(unanswered));
        }
        let unjudged = self.questions(|standing| matches!(standing, Standing::Answered(_)));
        (!unjudged.is_empty()).then_some(Waiting::Unjudged(unjudged))
    }

    /// The question `given` names by the number of its place; refused where this head asks no such one.
    fn named(&self, given: &Given) -> Result<&(Question, Standing), String> {
        let (_, questions) = given
            .place
            .checked_sub(1)
            .and_then(|at| self.points.get(at))
            .ok_or_else(|| format!("{given}: the places are 1 to {}", self.points.len()))?;
        questions
            .iter()
            .find(|(question, _)| question.set == given.set && question.question == given.question)
            .ok_or_else(|| {
                let asked: Vec<String> = questions
                    .iter()
                    .map(|(question, _)| format!("{} of {}", question.question, question.set))
                    .collect();
                format!("{given}: place {} is asked {}", given.place, asked.join(", "))
            })
    }
}
