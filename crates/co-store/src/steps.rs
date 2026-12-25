//! `steps.jsonl` in a task's folder: in which steps each row of its plan is built, and which of them are done.

use std::collections::BTreeMap;
use std::fmt;
use std::ops::RangeInclusive;
use std::str::FromStr;

use co_core::{At, checked_text};
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::Points;
use crate::log::TaskRow;
use crate::store::StoreError;
use crate::task::{TaskFile, Tasks};

/// How many characters a step has at most: one line of a list.
const LONGEST: usize = 200;

/// What one step does, in a line.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct StepText(String);

/// A text that is no step.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[error("a step is one line of 1 to {LONGEST} characters: {0:?}")]
pub struct NoStep(String);

checked_text!(
    StepText,
    |text| !text.is_empty()
        && text.trim() == text
        && !text.contains(char::is_control)
        && text.chars().count() <= LONGEST,
    NoStep,
    NoStep
);

/// The steps of one row as their writer gives them, a line each, in the order they are done.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StepList(Vec<StepText>);

/// A text that is no list of steps.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum NoSteps {
    /// A line is no step.
    #[error(transparent)]
    Step(#[from] NoStep),
    /// Two lines say the same.
    #[error("two steps say the same: {0}")]
    Twice(StepText),
}

impl FromStr for StepList {
    type Err = NoSteps;

    /// A step for each line that is not empty, a list's `- ` before it left out.
    fn from_str(text: &str) -> Result<StepList, NoSteps> {
        let mut steps: Vec<StepText> = Vec::new();
        for line in text.lines().map(str::trim).filter(|line| !line.is_empty()) {
            let step: StepText = line.strip_prefix("- ").unwrap_or(line).trim_start().parse()?;
            if steps.contains(&step) {
                return Err(NoSteps::Twice(step));
            }
            steps.push(step);
        }
        Ok(StepList(steps))
    }
}

impl StepList {
    /// How many steps a row of `points` has: one is enough for the smallest, the one that says how it is seen to work.
    pub fn wanted(points: Option<Points>) -> RangeInclusive<usize> {
        match points.map(u8::from) {
            Some(0 | 1) => 1..=7,
            _ => 3..=7,
        }
    }

    /// Each step.
    pub fn iter(&self) -> impl ExactSizeIterator<Item = &StepText> {
        self.0.iter()
    }
}

/// A line of the file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StepRow {
    at: At,
    /// Who wrote it.
    session: String,
    /// The plan's row, by its short name.
    row: String,
    #[serde(flatten)]
    body: StepBody,
}

impl TaskRow for StepRow {
    const FILE: TaskFile = TaskFile::Steps;
}

/// What a line records.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
enum StepBody {
    /// The row's steps, in place of those before.
    Written { steps: Vec<StepText> },
    /// One of them is done.
    Done { step: StepText },
    /// A kind of a later version.
    #[serde(other)]
    Unknown,
}

impl StepRow {
    /// `steps` for the row named `row`, written by `session`.
    pub fn written(at: At, session: &str, row: &str, steps: StepList) -> StepRow {
        StepRow {
            at,
            session: session.to_owned(),
            row: row.to_owned(),
            body: StepBody::Written { steps: steps.0 },
        }
    }

    /// The mark of `session` on `step` of the row named `row`.
    pub fn done(at: At, session: &str, row: &str, step: &StepText) -> StepRow {
        StepRow {
            at,
            session: session.to_owned(),
            row: row.to_owned(),
            body: StepBody::Done { step: step.clone() },
        }
    }
}

/// When a step was done, and which session said so.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mark {
    /// When.
    pub at: At,
    /// The session.
    pub session: String,
}

/// One step of a row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RowStep {
    /// What it does.
    pub text: StepText,
    /// Its mark; none while it is not done.
    pub mark: Option<Mark>,
}

/// The steps of one row, in their order. Printed as `3 of 5`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Steps(Vec<RowStep>);

impl Steps {
    /// Each step.
    pub fn iter(&self) -> impl Iterator<Item = &RowStep> {
        self.0.iter()
    }

    /// The step that a reader counts as `number`, from 1.
    pub fn numbered(&self, number: usize) -> Option<&RowStep> {
        self.0.get(number.checked_sub(1)?)
    }

    /// How many are done.
    pub fn done(&self) -> usize {
        self.0.iter().filter(|step| step.mark.is_some()).count()
    }

    /// How many there are.
    pub fn all(&self) -> usize {
        self.0.len()
    }

    /// The steps that are done and that `list` does not have, so that their marks go with them.
    pub fn undone_by(&self, list: &StepList) -> impl Iterator<Item = &RowStep> {
        let done = self.0.iter().filter(|step| step.mark.is_some());
        done.filter(|step| !list.0.contains(&step.text))
    }

    /// The steps `texts`, each with the mark that the same text has here.
    fn rewritten(&self, texts: Vec<StepText>) -> Steps {
        let step = |text: StepText| RowStep {
            mark: self
                .0
                .iter()
                .find(|step| step.text == text)
                .and_then(|step| step.mark.clone()),
            text,
        };
        Steps(texts.into_iter().map(step).collect())
    }

    fn marked(&mut self, text: &StepText, mark: Mark) {
        // The first mark tells when it was done.
        if let Some(step) = self.0.iter_mut().find(|step| step.text == *text) {
            step.mark.get_or_insert(mark);
        }
    }
}

impl fmt::Display for Steps {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} of {}", self.done(), self.all())
    }
}

/// Why a task's steps do not read.
#[derive(Debug, Error)]
pub enum StepsError {
    /// The store could not be read.
    #[error(transparent)]
    Store(#[from] StoreError),
    /// A line is no row of the file.
    #[error("{task}/{} line {line}: {source}", TaskFile::Steps)]
    Unread {
        /// The task.
        task: String,
        /// The line's number, from 1.
        line: usize,
        /// Why it reads as no row.
        source: serde_json::Error,
    },
}

/// The steps of a task's rows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RowSteps(BTreeMap<String, Steps>);

impl RowSteps {
    /// Those of the task `task_id`, without a last line cut short.
    pub fn of(tasks: &(impl Tasks + ?Sized), task_id: &str) -> Result<RowSteps, StepsError> {
        let text = tasks.text(task_id, TaskFile::Steps)?;
        let whole = text.rfind('\n').map_or("", |end| &text[..end]);
        let mut rows = RowSteps::default();
        for (line, written) in (1..).zip(whole.lines()) {
            let row: StepRow = serde_json::from_str(written).map_err(|source| StepsError::Unread {
                task: task_id.to_owned(),
                line,
                source,
            })?;
            rows.add(row);
        }
        Ok(rows)
    }

    fn add(&mut self, row: StepRow) {
        let steps = self.0.entry(row.row).or_default();
        match row.body {
            StepBody::Written { steps: texts } => *steps = steps.rewritten(texts),
            StepBody::Done { step } => {
                let mark = Mark {
                    at: row.at,
                    session: row.session,
                };
                steps.marked(&step, mark);
            }
            StepBody::Unknown => {}
        }
    }

    /// Those of the row with the short name `row`; none where nobody wrote any.
    pub fn of_row(&self, row: &str) -> Option<&Steps> {
        self.0.get(row).filter(|steps| steps.all() > 0)
    }
}
