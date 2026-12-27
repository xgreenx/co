//! What whoever takes a row is asked before its code: whether each point of the owner that the row builds is built as he
//! asked. The answer stands in the task's log under the row, and the newest one holds.

use std::fmt;

use co_core::{
    AnsweredPoint,
    Elsewhere,
    PointAnswer,
    PointAnswered,
    PointId,
    Refusal,
};
use co_ledger::decisions::{
    Ledger,
    Moment,
    Point,
};
use co_store::{
    Plan,
    Row,
    stamp::UtcDay as _,
    task::Task,
};

use crate::{
    answers::OwnerPoint,
    company::{
        Company,
        CompanyError,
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
