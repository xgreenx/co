//! What whoever takes a row is asked before its code: whether each point of the owner that the row builds is built as he
//! asked. The answer stands in the task's log under the row, and the newest one holds.

use std::{
    collections::BTreeSet,
    fmt,
};

use co_core::{
    AnsweredPoint,
    Elsewhere,
    PointAnswer,
    PointAnswered,
    Refusal,
};
use co_store::{
    Plan,
    Row,
    task::Task,
};

use crate::{
    answers::{
        AskedOf,
        Named as _,
    },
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

/// A point that a row builds and nobody answered for it.
pub(crate) struct OpenPoint {
    /// The row's id.
    row: String,
    /// The point.
    point: AskedOf,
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

impl fmt::Display for OpenPoint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} (row {})", self.point, self.row)
    }
}

impl OpenPoint {
    /// The point's id, as a command names it.
    pub(crate) fn id(&self) -> String {
        self.point.id.to_string()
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
        let features: BTreeSet<String> = rows
            .iter()
            .flat_map(|row| row.features.iter().map(|feature| feature.named(own)))
            .collect();
        let points = self.asked_of(&features)?;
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
                            point.left_to(other, row, &task.id, plan)?;
                        }
                        taken.answered.push(PointAnswered {
                            row: row.id().to_owned(),
                            answered: answered.clone(),
                        });
                    }
                    None if before.is_some_and(|said| said.contains_key(&point.id)) => {}
                    None => taken.open.push(OpenPoint {
                        row: row.id().to_owned(),
                        point: point.clone(),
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
            Some(one) => Err(Refusal::new(format!(
                "no row that you take builds {}: leave out its `--point`.",
                one.point
            ))),
            None => Ok(taken),
        }
    }
}

impl AskedOf {
    /// Whether `row` of the task `own` builds it.
    fn built_by(&self, row: &Row, own: &str) -> bool {
        row.features
            .iter()
            .any(|feature| feature.named(own) == self.feature)
    }

    /// Refused unless `other` is an open row of `plan`, the plan of the task `own`, that builds it and is not `row`, which
    /// leaves it.
    fn left_to(
        &self,
        other: &str,
        row: &Row,
        own: &str,
        plan: &Plan,
    ) -> Result<(), Refusal> {
        let open = plan.open_rows();
        let builds = open.iter().any(|one| {
            one.id() == other && one.id() != row.id() && self.built_by(one, own)
        });
        match builds {
            true => Ok(()),
            false => Err(Refusal::new(format!(
                "{} is left to a row that builds it: {other} is no other open row of {own} that names {}.",
                self.id, self.feature
            ))),
        }
    }
}
