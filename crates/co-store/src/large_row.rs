//! A row that is too large to build as it stands, and how far its design is.

use std::fmt;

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
        if let Some(merged) = self.task.merged_design(row) {
            return format!(
                "{merged} is merged, and `co plan split {id}/{row}` writes its rows into the plan"
            );
        }
        let mut designs = self.task.designs.iter();
        let open = designs.find(|(pr, rows)| {
            rows.iter().any(|one| one == row) && !self.task.settled.contains_key(*pr)
        });
        match open {
            Some((pr, _)) => format!("{pr} is its design, and is open"),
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
