//! How much work a member holds now, against the points it should come to.

use std::{
    collections::BTreeSet,
    fmt,
};

use co_ledger::gripes::Minutes;
use co_store::Row;

use crate::free::FreeRow;

/// The points by which a sum may stay under the aim and still reach it.
pub(crate) const ABOUT: u32 = 1;
/// The most points of a row that nobody is asked to split.
const SMALL: u32 = 3;

/// What the company lets a member hold.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bounds {
    /// The points it should come to ([`Routing::allowance`](co_core::Routing::allowance)).
    pub allowance: u8,
    /// So long it stays with a piece that waits for somebody else ([`Waits::stuck`](co_ledger::times::Waits::stuck)).
    pub stuck: Minutes,
}

/// What a member can work on now, against the points it should come to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InWork {
    /// Its rows that wait for nothing, less one of a task for each open pull request there that names no row, and those that
    /// it stays with although they wait.
    pub(crate) rows: Vec<FreeRow>,
    /// Those of them that it let go for an answer, each behind the id of its task: the plan no longer says that it took them.
    pub(crate) parked: BTreeSet<(String, String)>,
    /// What it may hold.
    pub(crate) bounds: Bounds,
}

impl InWork {
    /// The points of `row`; a row that a lead gave none counts as one.
    pub(crate) fn weight(row: &Row) -> u32 {
        row.points.map_or(1, |points| u32::from(u8::from(points)))
    }

    /// Whether a part of `row` may be a row of its own.
    pub(crate) fn big(row: &Row) -> bool {
        InWork::weight(row) > SMALL
    }

    fn points(&self) -> u32 {
        self.rows.iter().map(|one| InWork::weight(&one.row)).sum()
    }

    /// The points that are still missing.
    pub(crate) fn left(&self) -> u32 {
        u32::from(self.bounds.allowance).saturating_sub(self.points())
    }

    /// It without `row` of `task`.
    pub(crate) fn without(mut self, task: &str, row: &Row) -> InWork {
        self.rows
            .retain(|one| one.task != task || one.row.id() != row.id());
        self
    }

    /// It with `rows` of `task` too.
    pub(crate) fn with<'r>(
        mut self,
        task: &str,
        rows: impl IntoIterator<Item = &'r Row>,
    ) -> InWork {
        self.rows.extend(rows.into_iter().map(|row| FreeRow {
            task: task.to_owned(),
            row: row.clone(),
            reopened: None,
        }));
        self
    }

    /// Whether it stays under the aim.
    pub(crate) fn short(&self) -> bool {
        self.left() > ABOUT
    }

    /// Whether several rows go past the aim; one alone may be of any size.
    pub(crate) fn past(&self) -> bool {
        self.rows.len() > 1 && self.points() > u32::from(self.bounds.allowance)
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
            self.bounds.allowance,
            rows.join(", ")
        )
    }
}
