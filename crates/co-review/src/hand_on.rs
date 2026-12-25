//! What whoever takes a big row is asked before the work begins: whether part of it can go to somebody else.

use std::fmt;

use co_core::TEAM_LEAD;
use co_store::Row;
use co_store::task::Task;

/// A row just taken that is big enough to give part of it away.
#[derive(Clone, Copy, Debug)]
pub struct HandOn<'a> {
    task: &'a Task,
    points: u8,
}

impl<'a> HandOn<'a> {
    /// The points a row may have without the question.
    pub const WHOLE: u8 = 3;

    /// `row` of `task`, where it has more points than that.
    pub fn of(task: &'a Task, row: &Row) -> Option<HandOn<'a>> {
        let points = row.points.map(u8::from).filter(|points| *points > HandOn::WHOLE)?;
        Some(HandOn { task, points })
    }
}

impl fmt::Display for HandOn<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let HandOn { task, points } = self;
        writeln!(
            f,
            "This row is {points} points, more than {} points. Can part of it go to somebody else now? Then name that part \
             to the lead before you begin, with `co msg send {TEAM_LEAD} --body-file -`: the lead gives it a row of {}.",
            HandOn::WHOLE,
            task.id
        )
    }
}
