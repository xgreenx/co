//! A row that is designed before anybody builds it, and how far its design is.

use std::fmt;

use crate::{
    plan::{
        Points,
        Row,
    },
    task::{
        Of,
        Task,
    },
};

/// A row that nobody builds before its design, as it reads by how far that is.
pub struct LargeRow<'a> {
    /// Its task.
    task: &'a Task,
    /// The row.
    row: &'a Row,
}

impl<'a> LargeRow<'a> {
    /// `row` of `task`, where its design comes first: from [`Points::DESIGNED`] on, and from [`Points::DESIGNED_AT_RISK`] on
    /// where its `risk` names something. None for a row that somebody took, for a part of a design that is no larger than
    /// that, and once a merged design left the row one piece.
    pub fn of(task: &'a Task, row: &'a Row) -> Option<LargeRow<'a>> {
        let points = row.points?;
        let risky = row
            .risk
            .as_ref()
            .is_ok_and(|risk| risk.as_ref().is_some_and(|risk| risk.is_any()));
        let at_risk = risky
            && points >= Points::DESIGNED_AT_RISK
            && !task.designed.contains_key(row.id());
        let comes_first = points >= Points::DESIGNED || at_risk;
        (comes_first && row.taker().is_none() && !task.is_left_whole(row.id()))
            .then_some(LargeRow { task, row })
    }

    /// How far its design is, and what comes next.
    pub fn design(&self) -> String {
        let (id, row) = (&self.task.id, self.row.id());
        if let Some(merged) = self.task.merged_design(row) {
            return format!(
                "{merged} is merged, and `co plan split {id}/{row}` writes its rows into the plan"
            );
        }
        match self.task.open_requests_of(row, Of::Design).next() {
            Some(pr) => format!("{pr} is its design, and is open"),
            None => format!("`co pr design {id}/{row}` opens its design"),
        }
    }
}

impl fmt::Display for LargeRow<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "row {} of {} has {} points, so it is designed before anybody builds it: {}",
            self.row.id(),
            self.task.id,
            self.row.points.map_or(0, u8::from),
            self.design()
        )
    }
}
