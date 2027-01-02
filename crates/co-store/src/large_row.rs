//! A row that is designed before anybody builds it, and how far its design is.

use std::fmt;

use co_core::StaffLimits;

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
        let first = LargeRow::is_large(task, row) && row.taker().is_none();
        first.then_some(LargeRow { task, row })
    }

    /// Whether a design comes before the work on `row` of `task`, whoever has it.
    fn is_large(task: &Task, row: &Row) -> bool {
        let Some(points) = row.points else {
            return false;
        };
        let risky = row
            .risk
            .as_ref()
            .is_ok_and(|risk| risk.as_ref().is_some_and(|risk| risk.is_any()));
        let at_risk = risky
            && points >= Points::DESIGNED_AT_RISK
            && !task.designed.contains_key(row.id());
        (points >= Points::DESIGNED || at_risk) && !task.is_left_whole(row.id())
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

/// A large row whose design `co` opens nowhere, as the texts of its task stay with its members.
pub struct ReadByHand<'a> {
    task: &'a str,
    row: &'a str,
}

impl<'a> ReadByHand<'a> {
    /// `row` of `task`, where it is one by `limits`, whoever has it.
    pub fn of(
        limits: &StaffLimits,
        task: &'a Task,
        row: &'a Row,
    ) -> Option<ReadByHand<'a>> {
        let by_hand = limits.designs_first && !limits.designs_first_in(&task.id);
        (by_hand && LargeRow::is_large(task, row)).then(|| ReadByHand {
            task: &task.id,
            row: row.id(),
        })
    }
}

impl fmt::Display for ReadByHand<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let ReadByHand { task, row } = self;
        write!(
            f,
            "{task}/{row} gets no design by `co`, since the texts of {task} stay with its members: have them read one by hand \
             before somebody builds it."
        )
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
