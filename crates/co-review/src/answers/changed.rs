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
    raised::Answer,
    spec::FeatureName,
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

impl<S: AsRef<ReadStore>> Company<'_, S> {
    /// Why a change of the task `task_id` that builds `changed` can't be approved yet; none where the owner said yes to
    /// each.
    pub(crate) fn unagreed(
        &self,
        task_id: &str,
        changed: &[ChangedPoint],
    ) -> Result<Option<String>, CompanyError> {
        if changed.is_empty() {
            return Ok(None);
        }
        let task: TaskId = task_id
            .parse()
            .map_err(|_| Refusal::new(format!("{task_id} is no task")))?;
        let told = self.questions.of(&[task])?;
        let waits: Vec<String> = changed
            .iter()
            .filter_map(|point| {
                point.waits(point.asked.as_ref().and_then(|asked| told.answer(asked)))
            })
            .collect();
        Ok((!waits.is_empty()).then(|| waits.join("; ")))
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

    /// The row of the request at `at` that builds `point`.
    fn about(&self, at: AskedAt<'_>, point: &OwnerPoint) -> Result<About, CompanyError> {
        let task = self.store.load(at.task_id)?;
        let plan = self.store.plan(at.task_id)?;
        let rows = task.rows_of(at.pr);
        let row = plan.every().iter().find(|row| {
            let builds =
                |feature: &FeatureName| feature.qualified(at.task_id) == point.feature();
            rows.iter().any(|one| one == row.id()) && row.features.iter().any(builds)
        });
        let about = match row {
            Some(row) => format!("{}/{}", at.task_id, row.id()),
            None => at.task_id.to_owned(),
        };
        let about: Result<About, AboutError> = about.parse();
        Ok(about.map_err(Refusal::from)?)
    }
}
