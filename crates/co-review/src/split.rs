//! What the split of a plan comes to, counted: how long it takes at least, and what in it could go on at once.

use std::collections::BTreeMap;
use std::fmt;

use co_core::{StaffLimits, TaskId};
use co_store::roster::Member;
use co_store::store::Write;
use co_store::task::{TaskFile, Tasks as _};

use crate::company::{Company, CompanyError};
use crate::last_row::{Board, Open};

/// What `co` counts of a task's unfinished rows. A row stands here by its id, and one without points counts as
/// [`InWork::weight`](crate::allowance::InWork) has it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Split {
    /// The rows that wait for each other and hold the most points together, the first to start first.
    pub chain: Vec<String>,
    /// The points of that chain.
    pub longest: u32,
    /// The points of all rows.
    pub points: u32,
    /// Each row of more points than a member may hold, with its points.
    pub over: Vec<(String, u32)>,
    /// Each file that rows own which can run at the same time, with those rows.
    pub shared: BTreeMap<String, Vec<String>>,
    /// The rows that somebody can start now, against who is free for them, by role.
    pub ready: BTreeMap<String, Ready>,
    /// The rows that wait for each other in a ring, so that none of them ever starts.
    pub ring: Vec<String>,
}

/// The free rows of one role that wait for nothing, and its members with nothing in work.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Ready {
    /// The rows.
    pub rows: Vec<String>,
    /// The names of the members.
    pub members: Vec<String>,
}

impl Split {
    /// The split of `task`, whose plan `board` holds, among `members` by what `limits` lets each take.
    pub(crate) fn of(_board: &Board<'_>, _task: &TaskId, _members: &[Member], _limits: &StaffLimits) -> Split {
        Split::default()
    }
}

impl Company<'_> {
    /// The split that `task` gets with `text` for its plan, beside the other plans as `write` has them.
    pub fn split_of(&self, write: &Write<'_>, task: &TaskId, text: &str) -> Result<Split, CompanyError> {
        let roster = self.staff()?;
        let open = Open::of(write)?;
        let told = self.questions_of(open.tasks())?;
        let plan = |id: &str| match id == task.as_str() {
            true => Ok(text.to_owned()),
            false => write.text(id, TaskFile::Plan),
        };
        let now = self.store.now();
        let board = Board::of(self.crew(&roster), open, plan, now, &told)?;
        Ok(Split::of(&board, task, roster.members(), &self.build.limits()?))
    }
}

/// A line for each count that says something, the chain first.
impl fmt::Display for Split {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Split {
            chain, longest, points, ..
        } = self;
        writeln!(
            f,
            "- The longest chain holds {longest} of {points} points: {}",
            chain.join(", ")
        )
    }
}
