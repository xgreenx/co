//! What whoever takes a row is asked before its code: whether each point of the owner that the row builds is built as he
//! asked. The answer stands in the task's log under the row, and the newest one holds.

use std::{
    collections::BTreeMap,
    fmt,
    slice,
};

use co_core::{
    AnsweredPoint,
    Elsewhere,
    Instead,
    PointAnswer,
    PointAnswered,
    PointId,
    QuestionId,
    Refusal,
    TaskId,
};
use co_ledger::decisions::{
    Ledger,
    Moment,
    Point,
};
use co_messages::question::{
    About,
    AboutError,
    Change,
};
use co_store::{
    Plan,
    Row,
    raised::Answer,
    stamp::UtcDay as _,
    task::{
        Task,
        Tasks as _,
    },
};

use crate::{
    answers::{
        AsksOwner,
        OwnerPoint,
    },
    company::{
        Company,
        CompanyError,
        NotOne as _,
    },
    sets::Questions,
};

/// The question to whoever takes a row, and the points it may be about.
pub(crate) struct BeforeCode {
    /// The question.
    text: String,
    /// The points that the open rows of the task name.
    points: Vec<AskedOf>,
}

/// A point of the owner that a feature names.
struct AskedOf {
    /// Its id.
    id: PointId,
    /// The feature, `T-0001/Talk`.
    feature: String,
    /// It with the owner's words.
    said: String,
}

impl From<Point<'_>> for AskedOf {
    fn from(point: Point<'_>) -> AskedOf {
        AskedOf {
            id: point.id,
            feature: point.feature.to_string(),
            said: OwnerPoint::from(point).to_string(),
        }
    }
}

/// A point that a row builds and nobody answered for it.
pub(crate) struct OpenPoint {
    /// The row's id.
    row: String,
    /// The point.
    id: PointId,
    /// It with the owner's words.
    said: String,
}

/// What the points of the rows a member takes come to.
#[derive(Default)]
pub(crate) struct PointsTaken {
    /// The question.
    pub(crate) text: String,
    /// Those without an answer.
    pub(crate) open: Vec<OpenPoint>,
    /// The answers given with the take.
    pub(crate) answered: Vec<PointAnswered>,
}

impl PointsTaken {
    /// Those of rows that build no point which is asked about. Refused where the answers `given` are about one.
    pub(crate) fn unasked(given: &[AnsweredPoint]) -> Result<PointsTaken, Refusal> {
        match given.first() {
            Some(one) => Err(PointsTaken::stray(one)),
            None => Ok(PointsTaken::default()),
        }
    }

    /// Why `one` answers nothing.
    fn stray(one: &AnsweredPoint) -> Refusal {
        Refusal::new(format!(
            "no row that you take builds {}: leave out its `--point`.",
            one.point
        ))
    }
}

impl fmt::Display for OpenPoint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} (row {})", self.said, self.row)
    }
}

impl OpenPoint {
    /// The point's id.
    pub(crate) fn id(&self) -> PointId {
        self.id
    }
}

impl Company<'_> {
    /// What a take of rows of `plan`, the plan of the task `own`, asks before their code; none where the settings ask
    /// nothing or no open row names a point.
    pub(crate) fn before_code(
        &self,
        own: &str,
        plan: &Plan,
    ) -> Result<Option<BeforeCode>, CompanyError> {
        let (questions, _) = Questions::of_approve(self.build)?;
        let Some(text) = questions.as_ref().and_then(Questions::before_code) else {
            return Ok(None);
        };
        let rows = plan.open_rows();
        let rows: Vec<String> = rows.iter().map(|row| row.id().to_owned()).collect();
        let features = plan.features_of(own, &rows);
        if features.is_empty() {
            return Ok(None);
        }
        let store = self.store;
        let ledger = Ledger::of(store)?;
        let moment = Moment::at(store, store.now().utc_day());
        let points = ledger.points_for(&features, &moment);
        let points: Vec<AskedOf> = points.into_iter().map(AskedOf::from).collect();
        Ok((!points.is_empty()).then(|| BeforeCode {
            text: text.to_owned(),
            points,
        }))
    }
}

impl BeforeCode {
    /// What the take of `rows` of `task` with the answers `given` leaves open and what it answers. Refused where an answer
    /// is about a point that none of `rows` builds, or leaves one to a row of `plan` that does not build it.
    pub(crate) fn of_take<'r>(
        &self,
        task: &Task,
        plan: &Plan,
        rows: impl Iterator<Item = &'r Row>,
        given: &[AnsweredPoint],
    ) -> Result<PointsTaken, Refusal> {
        let mut taken = PointsTaken {
            text: self.text.clone(),
            ..PointsTaken::default()
        };
        for row in rows {
            let before = task.points.get(row.id());
            for point in self
                .points
                .iter()
                .filter(|point| point.built_by(row, &task.id))
            {
                let answer = given.iter().rfind(|one| one.point == point.id);
                match answer {
                    Some(answered) => {
                        if let PointAnswer::In(Elsewhere { row: other, .. }) =
                            &answered.answer
                        {
                            if other == row.id() {
                                return Err(Refusal::new(format!(
                                    "{} is left to {other} by {other} itself: answer whether it is built as asked.",
                                    point.id
                                )));
                            }
                            plan.left_to(&task.id, other, &point.feature).map_err(
                                |why| Refusal::new(format!("{}: {why}.", point.id)),
                            )?;
                        }
                        taken.answered.push(PointAnswered {
                            row: row.id().to_owned(),
                            answered: answered.clone(),
                            // The same answer again stays with the question it was put by.
                            asked: before
                                .and_then(|said| said.get(&point.id))
                                .filter(|said| said.answered == *answered)
                                .and_then(|said| said.asked),
                        });
                    }
                    None if before.is_some_and(|said| said.contains_key(&point.id)) => {}
                    None => taken.open.push(OpenPoint {
                        row: row.id().to_owned(),
                        id: point.id,
                        said: point.said.clone(),
                    }),
                }
            }
        }
        let stray = given.iter().find(|one| {
            !taken
                .answered
                .iter()
                .any(|kept| kept.answered.point == one.point)
        });
        match stray {
            Some(one) => Err(PointsTaken::stray(one)),
            None => Ok(taken),
        }
    }
}

impl AskedOf {
    /// Whether `row` of the task `own` builds it.
    fn built_by(&self, row: &Row, own: &str) -> bool {
        row.features
            .iter()
            .any(|feature| feature.qualified(own) == self.feature)
    }
}

/// What the answers to the points of a row led to.
pub struct PointsPut {
    /// The row's id.
    pub row: String,
    /// The points that would be built otherwise than the owner said, each with the question that asks him now.
    pub asked: Vec<PointAnswered>,
}

/// Each question with what it proposes, and that the row rests.
impl fmt::Display for PointsPut {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for said in &self.asked {
            let AnsweredPoint { point, answer } = &said.answered;
            let asked = said
                .asked
                .map(|asked| format!("{asked} asks the owner about "));
            writeln!(f, "{}{point}, {answer}", asked.unwrap_or_default())?;
        }
        match self.asked.is_empty() {
            true => Ok(()),
            false => writeln!(
                f,
                "Row {} rests until he answers: build nothing of it before.",
                self.row
            ),
        }
    }
}

impl Company<'_> {
    /// Keeps the answers `given` for the row of `task` that `words` name, which this member has, in place of those that
    /// stand. Refused where one is about a point that the row does not build, or leaves it to a row that does not.
    /// Answers the row with the questions that still ask the owner about an answer that no longer stands.
    pub fn answer_points(
        &mut self,
        task: &TaskId,
        words: &[&str],
        given: &[AnsweredPoint],
    ) -> Result<(String, Vec<QuestionId>), CompanyError> {
        for one in given {
            self.clean(&one.answer.to_string())?;
        }
        let roster = self.staff()?;
        let member = self.standing(&roster)?;
        let store = self.store;
        let (row, before) = store.write(|write| {
            let plan = write.plan(task.as_str())?;
            let named = plan.named(words);
            let [row] = &named[..] else {
                return Err(task.not_one(words, &named).into());
            };
            let known = write.load(task.as_str())?;
            let session = self.known(&known, &roster);
            let id = known.member_of(&session).unwrap_or(&session.id);
            let name = known.names.get(id).unwrap_or(&member.name);
            if row.taker() != Some(name.as_str()) {
                return Err(Refusal::new(format!(
                    "{task} row {} is not yours: whoever took it answers its points.",
                    row.id()
                ))
                .into());
            }
            let taken = match self.before_code(task.as_str(), &plan)? {
                Some(asked) => asked.of_take(&known, &plan, [row].into_iter(), given)?,
                None => PointsTaken::unasked(given)?,
            };
            let mut before = Vec::new();
            for said in taken.answered {
                let last = known.points.get(row.id());
                let last = last.and_then(|last| last.get(&said.answered.point));
                before.extend(
                    last.filter(|last| last.asked != said.asked)
                        .and_then(|last| last.asked),
                );
                self.append(write, task.as_str(), said.into(), None)?;
            }
            Ok::<_, CompanyError>((row.id().to_owned(), before))
        })?;
        let open = self.of_these(task, before, |answer| answer.is_none())?;
        Ok((row, open))
    }

    /// Those of the questions `asked` about `task` whose answer `is` so.
    fn of_these(
        &self,
        task: &TaskId,
        mut asked: Vec<QuestionId>,
        is: impl Fn(Option<&Answer>) -> bool,
    ) -> Result<Vec<QuestionId>, CompanyError> {
        if !asked.is_empty() {
            let told = self.questions.of(slice::from_ref(task))?;
            asked.retain(|one| is(told.answer(one)));
        }
        Ok(asked)
    }

    /// Asks the owner by `owner` about each point that `row` of `task` would build otherwise than he said and that he
    /// was not asked about, or whose question was taken back, and keeps each question with its answer.
    pub fn put_points(
        &mut self,
        task: &TaskId,
        row: &str,
        owner: &dyn AsksOwner,
    ) -> Result<PointsPut, CompanyError> {
        let store = self.store;
        let known = store.load(task.as_str())?;
        let about: Result<About, AboutError> = format!("{task}/{row}").parse();
        let about = about.map_err(Refusal::from)?;
        let mut put = PointsPut {
            row: row.to_owned(),
            asked: Vec::new(),
        };
        let points = known.points.get(row).into_iter().flat_map(BTreeMap::values);
        let asked: Vec<QuestionId> =
            points.clone().filter_map(|said| said.asked).collect();
        let taken_back =
            self.of_these(task, asked, |answer| answer == Some(&Answer::TakenBack))?;
        for said in points {
            let AnsweredPoint { point, answer } = &said.answered;
            let PointAnswer::Changed(Instead { proposed, why }) = answer else {
                continue;
            };
            if said.asked.is_some_and(|asked| !taken_back.contains(&asked)) {
                continue;
            }
            // The daemon asks him, and it may write: the store is not held meanwhile. Killed here, the same call finds
            // the question that is open and keeps its number.
            let asked = owner.change(&Change {
                about: about.clone(),
                point: *point,
                proposed: proposed.clone(),
                why: why.clone(),
                request: None,
            })?;
            let said = PointAnswered {
                asked: Some(asked),
                ..said.clone()
            };
            store.write(|write| {
                self.append(write, task.as_str(), said.clone().into(), None)
            })?;
            put.asked.push(said);
        }
        Ok(put)
    }
}
