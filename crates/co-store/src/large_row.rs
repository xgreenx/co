//! A row that is too large to build as it stands, and how far its design is.

use std::fmt;

use co_core::PullRequestRef;

use crate::{
    plan::Row,
    task::Task,
};

/// A row that is designed and split before anybody builds it, as it reads by how far its design is.
pub struct LargeRow<'a> {
    /// Its task.
    pub task: &'a Task,
    /// The row.
    pub row: &'a Row,
}

impl LargeRow<'_> {
    /// How far its design is, and what comes next.
    pub fn design(&self) -> String {
        let (id, row) = (&self.task.id, self.row.id());
        let of_row = |(_, rows): &(&PullRequestRef, &Vec<String>)| {
            rows.iter().any(|one| one == row)
        };
        let designs = self.task.designs.iter().filter(of_row).map(|(pr, _)| pr);
        let is_open = |pr: &PullRequestRef| !self.task.settled.contains_key(pr);
        let furthest = designs
            .filter(|pr| is_open(pr) || self.task.merged(pr))
            .max_by_key(|pr| self.task.merged(pr));
        match furthest {
            Some(pr) if is_open(pr) => format!("{pr} is its design, and is open"),
            Some(pr) => format!(
                "{pr} is merged, and `co plan split {id}/{row}` writes its rows into the plan"
            ),
            None => format!("`co pr design {id}/{row} --role <role>` opens its design"),
        }
    }
}

impl fmt::Display for LargeRow<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "row {} of {} has {} points, so it is designed and split before anybody builds it: {}",
            self.row.id(),
            self.task.id,
            self.row.points.map_or(0, u8::from),
            self.design()
        )
    }
}
