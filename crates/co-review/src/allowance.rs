//! How much work a member holds now, against what it may hold.

use std::fmt;

use co_store::Row;

use crate::free::FreeRow;

/// What a member can work on now, against the points it may hold.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InWork {
    /// Its rows that wait for nothing, less one of a task for each open pull request there that names no row.
    pub(crate) rows: Vec<FreeRow>,
    /// The points it may hold ([`Routing::allowance`](co_core::Routing::allowance)).
    pub(crate) allowance: u8,
}

impl InWork {
    /// The points of `row`; a row that a lead gave none counts as one.
    pub(crate) fn weight(row: &Row) -> u32 {
        row.points.map_or(1, |points| u32::from(u8::from(points)))
    }

    fn points(&self) -> u32 {
        self.rows.iter().map(|one| InWork::weight(&one.row)).sum()
    }

    /// The points it may still take.
    pub(crate) fn left(&self) -> u32 {
        u32::from(self.allowance).saturating_sub(self.points())
    }

    /// It without `row` of `task`.
    pub(crate) fn without(mut self, task: &str, row: &Row) -> InWork {
        self.rows.retain(|one| one.task != task || one.row.id() != row.id());
        self
    }

    /// Whether `row` fits: one of more points than a member may hold goes to somebody with nothing in work.
    pub fn fits(&self, row: &Row) -> bool {
        self.points() == 0 || InWork::weight(row) <= self.left()
    }
}

/// How much it is, and each row with its points.
impl fmt::Display for InWork {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let row = |one: &FreeRow| match one.row.points {
            Some(points) => format!("{} {} ({points})", one.task, one.row.id()),
            None => format!("{} {} (none given, so 1)", one.task, one.row.id()),
        };
        let rows: Vec<String> = self.rows.iter().map(row).collect();
        write!(
            f,
            "{} of {} points in work: {}",
            self.points(),
            self.allowance,
            rows.join(", ")
        )
    }
}
