//! What goes together in one request: so many changes at most, small together, none of which goes in by itself or changes a
//! workflow. The groups of the line, the refusal of one request more and `co pr join` ask [`Piece::together`] alone.

use std::{
    collections::BTreeMap,
    fmt,
};

use co_store::order::Subtask;
use serde::{
    Deserialize,
    Serialize,
};

/// How many changes go into one request at most: more of them, and a finding on one holds too many others.
pub(crate) const MOST: usize = 3;

/// The folder of the workflows, whose files no join pushes.
const WORKFLOWS: &str = ".github/workflows/";

/// How many lines a change without points has at most to go in with others.
const SMALL: u64 = 1500;

/// A row of a plan that a change is for.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Counted {
    /// The row.
    pub row: Subtask,
    /// Its points; none while it has none.
    pub points: Option<u32>,
}

impl Counted {
    /// Those of `now`, each with the points that it had `before`, where it had some.
    pub(crate) fn kept(before: &[Counted], now: Vec<Counted>) -> Vec<Counted> {
        let kept = now.into_iter().map(|one| {
            let had = before.iter().find(|had| had.row == one.row);
            let points = had.and_then(|had| had.points).or(one.points);
            Counted { points, ..one }
        });
        kept.collect()
    }
}

/// What a request has or would take in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Piece {
    /// How many changes it is.
    pub(crate) changes: usize,
    /// The rows that it is for.
    pub(crate) rows: Vec<Counted>,
    /// How many lines it changes; none where that is not known.
    pub(crate) lines: Option<u64>,
    /// Whether it changes a file of a workflow.
    pub(crate) workflow: bool,
    /// Whether it goes in by itself: its text or a team lead says so, or it mends the red main branch.
    pub(crate) alone: bool,
}

impl Piece {
    /// It, whose rows keep the points that they have in line, where it stands there as `in_line`.
    pub(crate) fn keeping(self, in_line: Option<&Piece>) -> Piece {
        let before = in_line.map_or(&[][..], |one| &one.rows);
        Piece {
            rows: Counted::kept(before, self.rows),
            ..self
        }
    }

    /// Whether one of `files` is a workflow's.
    pub(crate) fn has_workflow(files: &[String]) -> bool {
        files.iter().any(|file| file.starts_with(WORKFLOWS))
    }

    /// Whether `pieces` go together into one request of `most` points. A row that several are for counts once.
    pub(crate) fn together<'p>(
        pieces: impl IntoIterator<Item = &'p Piece>,
        most: u32,
    ) -> Result<(), Misfit> {
        let pieces: Vec<&Piece> = pieces.into_iter().collect();
        let rows = pieces.iter().flat_map(|one| &one.rows);
        let points: BTreeMap<&Subtask, u32> = rows
            .filter_map(|one| Some((&one.row, one.points?)))
            .collect();
        let changes: usize = pieces.iter().map(|one| one.changes).sum();
        if pieces.iter().any(|one| one.alone) {
            Err(Misfit::Alone)
        } else if pieces.iter().any(|one| one.workflow) {
            Err(Misfit::Workflow)
        } else if changes > MOST {
            Err(Misfit::Many)
        } else if points.values().sum::<u32>() > most
            || pieces.iter().any(|one| one.is_long())
        {
            Err(Misfit::Large(most))
        } else {
            Ok(())
        }
    }

    /// Whether it is long and no row of it has points.
    fn is_long(&self) -> bool {
        let points = self.rows.iter().any(|one| one.points.is_some());
        !points && self.lines.is_some_and(|lines| lines > SMALL)
    }
}

/// Why pieces do not go together.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Misfit {
    /// One goes in by itself.
    Alone,
    /// One changes a workflow.
    Workflow,
    /// They are more changes than [`MOST`].
    Many,
    /// They have more than so many points, or one of them is long.
    Large(u32),
}

impl fmt::Display for Misfit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Misfit::Alone => f.write_str("one of both goes in by itself"),
            Misfit::Workflow => {
                f.write_str("one of both changes a workflow, whose files no join pushes")
            }
            Misfit::Many => {
                write!(f, "with it one request would hold more than {MOST} changes")
            }
            Misfit::Large(most) => write!(
                f,
                "with it one request would have more than {most} points, or one of both is large by itself"
            ),
        }
    }
}
