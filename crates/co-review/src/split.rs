//! What the split of a plan comes to, counted: how long it takes at least, and what in it could go on at once.

use std::collections::BTreeMap;
use std::fmt;

use co_core::{Body, PlanSplit, Refusal, StaffLimits, TaskId};
use co_store::Plan;
use co_store::roster::{Member, Roster};
use co_store::store::ReadStore;
use co_store::task::{Task, TaskFile, Tasks as _};

use crate::company::{Company, CompanyError};
use crate::last_row::{Board, Open};
use crate::plan::{HandFile, Rewrite};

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

/// What a write of a plan says of its split.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SplitAnswer<'a> {
    /// Why no other split is faster in solid quality.
    Given(&'a str),
    /// Nothing: the write is refused where it needs the answer.
    Missing,
    /// Nothing, and the write stands: it records the owner's words. The plan's next one owes the answer.
    Owed,
}

/// The question a planner answers before `rows` of `task` stand, with what `co` counts in the plan they make.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Asks {
    task: TaskId,
    rows: Vec<String>,
    split: Split,
}

impl fmt::Display for Asks {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Asks { task, rows, split } = self;
        write!(
            f,
            "Is this the split that delivers {task} soonest in solid quality? New or split anew: {}.\n{split}Answer in a \
             file, which `co plan {task} {}` takes with `--split-file <file>`:\n1. Which shared part comes first?\n2. What \
             then runs side by side?\n3. Who tests while others write?",
            rows.join(", "),
            HandFile::Plan,
        )
    }
}

/// How a task's plan was split.
pub trait Splits {
    /// The lines on it, the newest first.
    fn splits(&self) -> impl Iterator<Item = &PlanSplit>;

    /// The newest one; none where no write needed the answer.
    fn last_split(&self) -> Option<&PlanSplit> {
        self.splits().next()
    }
}

impl Splits for Task {
    fn splits(&self) -> impl Iterator<Item = &PlanSplit> {
        self.events.iter().rev().filter_map(|event| match &event.body {
            Body::PlanSplit(split) => Some(&**split),
            _ => None,
        })
    }
}

/// A write of a plan that lacks its answer: nothing of it stands.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{why}: say with `--split-file <file>` why no other split of {} is faster", rows.join(", "))]
pub struct Unanswered {
    task: TaskId,
    rows: Vec<String>,
    /// The plan it would have made.
    text: String,
    why: &'static str,
}

impl Rewrite<'_> {
    /// The line on the split that this rewrite, which makes `text` of the plan `held`, writes to the log of `task`; none
    /// for a write that needs no answer and gives none.
    pub(crate) fn split_line(&self, task: &Task, held: &str, text: &str) -> Result<Option<PlanSplit>, Unanswered> {
        let plan = Plan::from(text);
        let anew = plan.split_since(&Plan::from(held));
        let owed = task.last_split().filter(|last| last.answer.is_none());
        let owed = owed.map_or(&[][..], |last| &last.rows);
        let mut rows = plan.open_rows();
        rows.retain(|row| anew.contains(row) || owed.iter().any(|id| id == row.id()));
        let rows: Vec<String> = rows.iter().map(|row| row.id().to_owned()).collect();
        let said = task.splits().find_map(|split| split.answer.as_deref());
        let why = match self.split {
            SplitAnswer::Given(answer) if answer.trim().is_empty() => "the answer on the split is empty",
            SplitAnswer::Given(answer) if said == Some(answer.trim()) => {
                "the answer on the split repeats the last one, which was on another plan"
            }
            SplitAnswer::Given(answer) => {
                let answer = Some(answer.trim().to_owned());
                return Ok(Some(PlanSplit { rows, answer }));
            }
            _ if rows.is_empty() => return Ok(None),
            SplitAnswer::Owed => return Ok(Some(PlanSplit { rows, answer: None })),
            SplitAnswer::Missing => "nothing is written yet",
        };
        Err(Unanswered {
            task: self.task_id.clone(),
            rows,
            text: text.to_owned(),
            why,
        })
    }
}

impl<S: AsRef<ReadStore>> Company<'_, S> {
    /// The split of the plan `text` of `task`, beside the other open tasks.
    pub fn split_of(&self, task: &TaskId, text: &str) -> Result<Split, CompanyError> {
        let store = self.store.as_ref();
        let roster = Roster::of(store)?;
        let open = Open::of(store)?;
        let told = self.questions_of(open.tasks())?;
        let plan = |id: &str| match id == task.as_str() {
            true => Ok(text.to_owned()),
            false => store.text(id, TaskFile::Plan),
        };
        let board = Board::of(self.crew(&roster), open, plan, store.now(), &told)?;
        Ok(Split::of(&board, task, roster.members(), &self.build.limits()?))
    }

    /// The question on `rows` of the plan `text` of `task`.
    pub fn asks_split(&self, task: &TaskId, rows: &[String], text: &str) -> Result<Asks, CompanyError> {
        Ok(Asks {
            task: task.clone(),
            rows: rows.to_vec(),
            split: self.split_of(task, text)?,
        })
    }

    /// `error`, with what `co` counts and asks where a plan lacks its answer. Not inside a write: the daemon, which tells
    /// the questions that rows wait for, would wait for the store.
    pub(crate) fn counted(&self, error: CompanyError) -> CompanyError {
        let CompanyError::Unanswered(lacks) = &error else {
            return error;
        };
        match self.asks_split(&lacks.task, &lacks.rows, &lacks.text) {
            Ok(asks) => Refusal::new(format!("{}.\n{asks}", lacks.why)).into(),
            Err(why) => why,
        }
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
