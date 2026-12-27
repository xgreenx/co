//! The points of the owner that a change builds otherwise than he said: each is put to him with what is proposed in its
//! place, and its approve waits until he says yes.

use std::{
    fmt,
    slice,
};

use co_core::{
    Instead,
    PointAnswer,
    QuestionId,
    Refusal,
    TaskId,
};
use co_messages::question::{
    About,
    AboutError,
    Change,
};
use co_store::{
    raised::{
        Answer,
        TaskQuestions,
    },
    store::{
        ReadStore,
        Store,
    },
    task::Tasks as _,
};

use super::{
    AnswerLog,
    Answered,
    AskedAt,
    AskedHead,
    AskedPlace,
    GivenAnswers,
    OwnerPoint,
    Question,
};
use crate::company::{
    Company,
    CompanyError,
};

/// The answer by which the owner lets a point be built as proposed.
const YES: &str = "yes";

/// Puts a point that would be built otherwise to the owner.
pub trait AsksOwner {
    /// The question that asks `change`: the one that is open there already, else a new one.
    fn change(&self, change: &Change) -> Result<QuestionId, Refusal>;
}

/// The answers an author gives, and who puts to the owner what they say was changed.
#[derive(Clone, Copy)]
pub struct Answering<'a> {
    /// The answers.
    pub answers: &'a GivenAnswers,
    /// Puts a changed point to the owner.
    pub owner: &'a dyn AsksOwner,
}

/// A point of the owner that a change builds otherwise than he said, with the question put to him.
#[derive(Clone, Debug, PartialEq)]
pub struct ChangedPoint {
    /// The point, with his words.
    pub(crate) point: OwnerPoint,
    /// What is proposed in their place, and why.
    pub(crate) changed: Instead,
    /// The question that asks him; none in an answer that named none.
    pub(crate) asked: Option<QuestionId>,
}

impl fmt::Display for ChangedPoint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Instead { proposed, why } = &self.changed;
        if let Some(asked) = &self.asked {
            write!(f, "{asked}: ")?;
        }
        write!(f, "{}. Proposed: {proposed} Why: {why}", self.point)
    }
}

impl ChangedPoint {
    /// Why its approve waits, by how the owner answered; none once he said yes.
    fn waits(&self, answer: Option<&Answer>) -> Option<String> {
        let point = &self.point;
        let again = "answer the point again";
        let Some(asked) = &self.asked else {
            return Some(format!("nobody asked the owner about {point}: {again}"));
        };
        Some(match answer {
            Some(answer) if answer.says(YES) => return None,
            None => format!("{asked} waits for the owner's answer about {point}"),
            Some(Answer::TakenBack) => {
                format!("{asked} about {point} was taken back: {again}")
            }
            Some(Answer::Words(_) | Answer::Wordless) => format!(
                "the owner did not say yes to {asked} about {point}: build it as he says there, then {again}"
            ),
        })
    }
}

/// The points of a change that are built otherwise than the owner said, with his answers.
pub(crate) struct OwnersAnswers<'c> {
    changed: &'c [ChangedPoint],
    told: TaskQuestions,
}

impl OwnersAnswers<'_> {
    fn each(&self) -> impl Iterator<Item = (&ChangedPoint, Option<&Answer>)> {
        self.changed.iter().map(|point| {
            let asked = point.asked.as_ref();
            (point, asked.and_then(|asked| self.told.answer(asked)))
        })
    }

    /// Why the change can't be approved yet; none where he said yes to each.
    pub(crate) fn waits(&self) -> Option<String> {
        let waits: Vec<String> = self
            .each()
            .filter_map(|(point, answer)| point.waits(answer))
            .collect();
        (!waits.is_empty()).then(|| waits.join("; "))
    }
}

/// His words on each point that he answered, a line each: what he adds to a yes counts as much.
impl fmt::Display for OwnersAnswers<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.each()
            .try_for_each(|(point, answer)| match answer.and_then(Answer::words) {
                Some(words) => writeln!(f, "{point} The owner answered: “{words}”"),
                None => Ok(()),
            })
    }
}

impl<S: AsRef<ReadStore>> Company<'_, S> {
    /// The owner's answers about the points `changed` of the task `task_id`.
    pub(crate) fn owners_answers<'c>(
        &self,
        task_id: &str,
        changed: &'c [ChangedPoint],
    ) -> Result<OwnersAnswers<'c>, CompanyError> {
        let told = if changed.is_empty() {
            TaskQuestions::default()
        } else {
            let task: TaskId = task_id
                .parse()
                .map_err(|_| Refusal::new(format!("{task_id} is no task")))?;
            self.questions.of(&[task])?
        };
        Ok(OwnersAnswers { changed, told })
    }
}

impl AskedHead {
    /// The point of the owner that `question` is about; none for another place.
    fn point_of(&self, question: &Question) -> Option<&OwnerPoint> {
        self.points
            .iter()
            .find_map(|(place, questions)| match place {
                AskedPlace::Point(point)
                    if questions.iter().any(|(one, _)| one == question) =>
                {
                    Some(point)
                }
                _ => None,
            })
    }
}

impl Company<'_, Store> {
    /// Puts each point that `answers` say was changed to the owner, and keeps the question's number with the answer.
    /// What an answer proposed already, there or before the code, is not asked again, unless that question was taken back. Answers the
    /// points that are newly asked.
    pub(crate) fn put_to_owner(
        &self,
        at: AskedAt<'_>,
        head: &AskedHead,
        owner: &dyn AsksOwner,
        answers: &mut [Answered],
    ) -> Result<Vec<ChangedPoint>, CompanyError> {
        let log = AnswerLog::of(self.store.as_ref(), at.task_id, at.pr)?;
        let task = self.store.load(at.task_id)?;
        let mut new = Vec::new();
        for answer in answers {
            let (Some(PointAnswer::Changed(changed)), Some(point)) =
                (&answer.point, head.point_of(&answer.to))
            else {
                continue;
            };
            let number = point.number()?;
            let about = self.about(at, point)?;
            let before = [
                task.asked_before_code(at.pr, number, &changed.proposed),
                log.put_to_owner(&answer.to, &changed.proposed),
            ];
            let mut before = before.into_iter().flatten().peekable();
            if before.peek().is_some() {
                let told = self.questions.of(slice::from_ref(&about.task))?;
                let mut stands =
                    before.filter(|put| told.answer(put) != Some(&Answer::TakenBack));
                if let Some(put) = stands.next() {
                    answer.asked = Some(put);
                    continue;
                }
            }
            let asked = owner.change(&Change {
                about,
                point: number,
                proposed: changed.proposed.clone(),
                why: changed.why.clone(),
                request: Some(at.pr.clone()),
            })?;
            new.push(ChangedPoint {
                point: point.clone(),
                changed: changed.clone(),
                asked: Some(asked),
            });
            answer.asked = Some(asked);
        }
        Ok(new)
    }

    /// The row of the request at `at` that builds `point`; its first where a row of another task names the feature.
    fn about(&self, at: AskedAt<'_>, point: &OwnerPoint) -> Result<About, CompanyError> {
        let task = self.store.load(at.task_id)?;
        let plan = self.store.plan(at.task_id)?;
        let rows = task.rows_of(at.pr);
        let builds = |row: &&String| {
            plan.features_of(at.task_id, slice::from_ref(*row))
                .contains(point.feature())
        };
        let about = match rows.iter().find(builds).or_else(|| rows.first()) {
            Some(row) => format!("{}/{row}", at.task_id),
            None => at.task_id.to_owned(),
        };
        let about: Result<About, AboutError> = about.parse();
        Ok(about.map_err(Refusal::from)?)
    }
}
