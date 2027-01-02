//! The points of the owner that a change builds otherwise than he said: each is put to him with what is proposed in its
//! place, and its approve waits until he says yes.

use std::{
    collections::BTreeSet,
    fmt,
    slice,
};

use co_core::{
    DifferenceId,
    Instead,
    PointAnswer,
    PointId,
    PullRequestRef,
    QuestionId,
    Refusal,
    TEAM_LEAD,
    TaskId,
};
use co_messages::question::{
    About,
    AboutError,
    Change,
    Whom,
};
use co_store::{
    Comes,
    Does,
    Mover,
    Plan,
    raised::{
        Answer,
        TaskQuestions,
    },
    store::{
        ReadStore,
        Store,
    },
    task::{
        Of,
        Task,
        Tasks as _,
    },
};

use super::{
    AnswerLog,
    Answered,
    AskedAt,
    AskedHead,
    AskedPlace,
    GivenAnswers,
    OwnerPoint,
    PointJudge as _,
    Question,
};
use crate::{
    company::{
        Company,
        CompanyError,
    },
    differs::{
        Again,
        Differences,
    },
};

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
    /// The difference from his order that it is, which asks him by itself; none for another.
    pub(crate) difference: Option<DifferenceId>,
}

impl fmt::Display for ChangedPoint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Instead { proposed, why } = &self.changed;
        if let Some(difference) = self.difference {
            write!(f, "{difference}: ")?;
        } else if let Some(asked) = &self.asked {
            write!(f, "{asked}: ")?;
        }
        let [proposed, why] =
            [proposed, why].map(|text| text.trim().trim_end_matches('.'));
        write!(f, "{}. Proposed: {proposed}. Why: {why}.", self.point)
    }
}

/// A question that still asks the owner about an answer in whose place another stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct StillAsks(pub QuestionId);

/// How it leaves his list.
impl fmt::Display for StillAsks {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let StillAsks(asked) = self;
        write!(
            f,
            "{asked} still asks the owner about the answer before: `co answer {asked} --take-back` takes it off."
        )
    }
}

/// What the answers of an author led to with the owner.
#[derive(Debug, Default)]
pub(crate) struct Put {
    /// The points that are newly asked.
    pub(crate) changed: Vec<ChangedPoint>,
    /// The questions that no answer stands behind any more.
    pub(crate) left: BTreeSet<StillAsks>,
    /// The word on the orders and the points to answer once more, for the author of a design who answered before it was shown;
    /// empty for another.
    pub(crate) again: String,
}

/// Why a change waits for what the owner says of its points, and who moves.
pub(crate) struct PointsWait {
    /// Why, in words.
    pub(crate) why: String,
    /// Its author, or the lead of the rows for a difference; nobody while each open point has its question with the owner.
    pub(crate) by: Mover,
}

impl ChangedPoint {
    /// Why its approve waits, by how the owner answered, and who moves; none once he said yes.
    fn waits(
        &self,
        answer: Option<&Answer>,
        differences: &Differences,
    ) -> Option<PointsWait> {
        if let Some(difference) = self.difference {
            // One that stands waits by itself.
            return differences.is_dropped(difference).then(|| PointsWait {
                why: format!(
                    "{difference} about {} was dropped: answer the point again, as it is built now",
                    self.point
                ),
                by: Mover::Author(Does::Clear),
            });
        }
        let why = self.unanswered(answer)?;
        let by = match (&self.asked, answer) {
            (Some(_), None) => Mover::Nobody(Comes::Answer),
            _ => Mover::Author(Does::Clear),
        };
        Some(PointsWait { why, by })
    }

    /// Why its approve waits, in words.
    fn unanswered(&self, answer: Option<&Answer>) -> Option<String> {
        let point = &self.point;
        let again = "answer the point again";
        let Some(asked) = &self.asked else {
            return Some(format!("nobody asked the owner about {point}: {again}"));
        };
        Some(match answer {
            Some(answer) if answer.says(Answer::YES) => return None,
            None => format!("{asked} waits for the owner's answer about {point}"),
            Some(Answer::TakenBack) => {
                format!("{asked} about {point} was taken back: {again}")
            }
            Some(Answer::Chosen { .. } | Answer::Words(_) | Answer::Wordless) => format!(
                "the owner did not say yes to {asked} about {point}: build it as he says there, then {again}"
            ),
        })
    }
}

/// The points of a change that are built otherwise than the owner said, with his answers.
pub(crate) struct OwnersAnswers<'c> {
    changed: &'c [ChangedPoint],
    told: TaskQuestions,
    /// The differences on the rows of the change.
    differences: Differences,
}

impl OwnersAnswers<'_> {
    fn each(&self) -> impl Iterator<Item = (&ChangedPoint, Option<&Answer>)> {
        self.changed.iter().map(|point| {
            let asked = point.asked.as_ref();
            (point, asked.and_then(|asked| self.told.answer(asked)))
        })
    }

    /// Why the change can't be approved yet, and who moves; none where he said yes to each.
    pub(crate) fn waits(&self) -> Option<PointsWait> {
        let waits = self
            .each()
            .filter_map(|(point, answer)| point.waits(answer, &self.differences));
        let (whys, movers): (Vec<String>, Vec<Mover>) =
            waits.map(|PointsWait { why, by }| (why, by)).unzip();
        (!whys.is_empty()).then(|| PointsWait {
            why: whys.join("; "),
            by: Mover::first(movers),
        })
    }
}

/// His words on each point that he answered, a line each: what he adds to a yes counts as much.
impl fmt::Display for OwnersAnswers<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.each().try_for_each(|(point, answer)| {
            let stands = point.difference.and_then(|id| self.differences.stand(id));
            match (stands, answer.and_then(Answer::words)) {
                (Some(stand), _) => {
                    writeln!(f, "{point} As for that difference, {stand}.")
                }
                (None, Some(words)) => {
                    writeln!(f, "{point} The owner answered: “{words}”")
                }
                (None, None) => Ok(()),
            }
        })
    }
}

impl<S: AsRef<ReadStore>> Company<'_, S> {
    /// The owner's answers about the points `changed` of the request `pr` of the task `task_id`.
    pub(crate) fn owners_answers<'c>(
        &self,
        (task_id, pr): (&str, &PullRequestRef),
        changed: &'c [ChangedPoint],
    ) -> Result<OwnersAnswers<'c>, CompanyError> {
        let told = match changed {
            [] => TaskQuestions::default(),
            _ => self.told_in(task_id)?,
        };
        let differences = match changed.iter().any(|point| point.difference.is_some()) {
            true => self.differences_at(pr)?,
            false => Differences::default(),
        };
        Ok(OwnersAnswers {
            changed,
            told,
            differences,
        })
    }

    /// The questions of the task `task_id`, with how each was answered.
    pub(crate) fn told_in(&self, task_id: &str) -> Result<TaskQuestions, CompanyError> {
        let task: TaskId = task_id
            .parse()
            .map_err(|_| Refusal::new(format!("{task_id} is no task")))?;
        Ok(self.questions.of(&[task])?)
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

/// An answer about a point of the owner, and what was put to him about the point before.
struct Reanswered<'a> {
    answer: &'a mut Answered,
    point: &'a OwnerPoint,
    number: PointId,
    /// The questions, by the row before its code and by the request's log.
    before: BTreeSet<QuestionId>,
}

impl Company<'_, Store> {
    /// Puts each point that `answers` say was changed to the owner, and keeps the question's number with the answer. What an
    /// answer proposed already, there or before the code, is not asked again, unless that question was taken back. Each is
    /// checked before he is asked about any.
    pub(crate) fn put_to_owner(
        &self,
        at: AskedAt<'_>,
        head: &AskedHead,
        owner: &dyn AsksOwner,
        answers: &mut [Answered],
    ) -> Result<Put, CompanyError> {
        let log = AnswerLog::of(self.store.as_ref(), at.task_id, at.pr)?;
        let task = self.store.load(at.task_id)?;
        let mut points = Vec::new();
        for answer in answers {
            let Some(point) = head.point_of(&answer.to) else {
                continue;
            };
            let number = point.number()?;
            let of_rows = task.rows_of(at.pr, Of::Any).iter();
            let of_rows =
                of_rows.filter_map(|row| task.points.get(row)?.get(&number)?.asked);
            points.push(Reanswered {
                before: of_rows.chain(log.asked_about(&answer.to)).collect(),
                answer,
                point,
                number,
            });
        }
        let answered = !points.is_empty();
        let told = match points.iter().all(|one| one.before.is_empty()) {
            true => TaskQuestions::default(),
            false => self.told_in(at.task_id)?,
        };
        let plan = self.store.plan(at.task_id)?;
        // The lead hears it anyway.
        let judge = Some(task.points_role(at.pr, &self.gone()?))
            .filter(|role| *role != TEAM_LEAD);
        let judge: Vec<Whom> = judge
            .map(|role| Whom::Role(role.to_owned()))
            .into_iter()
            .collect();
        let id: TaskId = at.task_id.parse().map_err(Refusal::of)?;
        let of_rows = task.rows_of(at.pr, Of::Any);
        let differences = match points.is_empty() {
            true => Differences::default(),
            false => self.differences_at(at.pr)?,
        };
        let mut put = Put::default();
        let mut asks = Vec::new();
        for one in points {
            let Reanswered {
                answer,
                point,
                number,
                before,
            } = one;
            let mut change = None;
            if let Some(PointAnswer::Changed(changed)) = &answer.point {
                answer.difference = differences.same(number, changed)?;
                let agreed = differences.agreed(number);
                let is_blind = answer.difference.is_none()
                    && !agreed.is_empty()
                    && task.is_design(at.pr)
                    && !log.has_answer(&answer.to);
                if is_blind {
                    put.again.push_str(&format!(
                        "{}, in this request's answers: in the words of that difference, or in your own, which then go to the \
                         owner.\n",
                        Again {
                            point: number,
                            stand: agreed,
                        }
                    ));
                    continue;
                }
                let proposed = [
                    task.asked_before_code(at.pr, number, &changed.proposed),
                    log.put_to_owner(&answer.to, &changed.proposed),
                ];
                // A difference asks the owner by itself, so an older question on it is left.
                answer.asked = proposed
                    .into_iter()
                    .flatten()
                    .filter(|_| answer.difference.is_none())
                    .find(|asked| told.answer(asked) != Some(&Answer::TakenBack));
                if answer.asked.is_none() && answer.difference.is_none() {
                    let asks = Change {
                        about: point.about(at, &task, &plan)?,
                        point: number,
                        proposed: changed.proposed.clone(),
                        why: changed.why.clone(),
                        request: Some(at.pr.clone()),
                        told: judge.clone(),
                    };
                    asks.check(point.words())?;
                    change = Some((asks, changed.clone(), point.clone()));
                }
            }
            let open = before
                .into_iter()
                .filter(|asked| told.answer(asked).is_none());
            put.left.extend(
                open.filter(|asked| answer.asked != Some(*asked))
                    .map(StillAsks),
            );
            if let Some(change) = change {
                asks.push((change, &mut answer.asked));
            }
        }
        for ((change, changed, point), kept) in asks {
            let asked = Some(owner.change(&change)?);
            *kept = asked;
            put.changed.push(ChangedPoint {
                point,
                changed,
                asked,
                difference: None,
            });
        }
        // The author answered by themself, so the word is shown now.
        if task.is_design(at.pr) && answered {
            put.again
                .insert_str(0, &self.word_told(&id, of_rows.iter().map(String::as_str))?);
        }
        Ok(put)
    }
}

impl OwnerPoint {
    /// The row of the request at `at`, of `task` with `plan`, that builds it; its first where a row of another task names
    /// the feature.
    fn about(&self, at: AskedAt<'_>, task: &Task, plan: &Plan) -> Result<About, Refusal> {
        let rows = task.rows_of(at.pr, Of::Any);
        let builds = |row: &&String| {
            plan.features_of(at.task_id, slice::from_ref(*row))
                .contains(self.feature())
        };
        let about = match rows.iter().find(builds).or_else(|| rows.first()) {
            Some(row) => format!("{}/{row}", at.task_id),
            None => at.task_id.to_owned(),
        };
        let about: Result<About, AboutError> = about.parse();
        Ok(about?)
    }
}
