//! `steps.jsonl` in a task's folder: in which steps each row of its plan is built, and which of them are done.

use std::collections::BTreeMap;
use std::fmt;
use std::ops::RangeInclusive;
use std::str::FromStr;

use co_core::{At, Body, Event, PrSettled, PrState, PullRequestRef, checked_text};
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::log::TaskRow;
use crate::store::StoreError;
use crate::task::{LoadError, Recorded, Task, TaskFile, Tasks};
use crate::{Points, Row};

/// How many characters a step has at most where it is written: one line of a list. A stored one reads at any length.
const LONGEST: usize = 200;

/// What one step does, in a line.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct StepText(String);

/// A text that is no step.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[error("a step is one line of text: {0:?}")]
pub struct NoStep(String);

checked_text!(
    StepText,
    |text| !text.is_empty() && text.trim() == text && !text.contains(char::is_control),
    NoStep,
    NoStep
);

/// What `co` sees of a row by itself, and marks each step with that begins with its word: `merged: the reader`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sight {
    /// `request:`: a request is linked to the row.
    Request,
    /// `merged:`: a request of the row merged.
    Merged,
    /// `live:`: the row ended with what was seen of it live.
    Live,
}

impl Sight {
    const ALL: [Sight; 3] = [Sight::Request, Sight::Merged, Sight::Live];

    fn word(self) -> &'static str {
        match self {
            Sight::Request => "request",
            Sight::Merged => "merged",
            Sight::Live => "live",
        }
    }

    /// Each time it was seen of `row` in `task`, the first one first, with who did it.
    fn seen(self, task: &Task, row: &str) -> Vec<Mark> {
        let own = |pr: &&PullRequestRef| task.rows_of(pr).iter().any(|of| of == row);
        let mut seen: Vec<Mark> = match self {
            Sight::Request => {
                let stands = |pr: &&PullRequestRef| {
                    let settled = task.settled.get(*pr);
                    settled.is_none_or(|settled| settled.body.state != PrState::Closed)
                };
                let links = task.prs.iter().filter(|(pr, _)| own(pr) && stands(pr));
                let mark = |(pr, by): (&PullRequestRef, &String)| {
                    Some(Mark {
                        at: task.linked_at(pr)?,
                        session: by.clone(),
                    })
                };
                links.filter_map(mark).collect()
            }
            Sight::Merged => {
                let merges = task.settled.iter().filter(|(pr, _)| own(pr) && task.merged(pr));
                let mark = |(_, settled): (_, &Recorded<PrSettled>)| Mark {
                    at: settled.at,
                    session: settled.session.clone(),
                };
                merges.map(mark).collect()
            }
            Sight::Live => {
                let ends = task.events.iter().filter(|event| match &event.body {
                    Body::Finished(finished) => Row::id_of(&finished.row) == row && finished.seen.is_some(),
                    _ => false,
                });
                let mark = |event: &Event| Mark {
                    at: event.at,
                    session: event.session.clone(),
                };
                ends.map(mark).collect()
            }
        };
        seen.sort_by_key(|mark| mark.at);
        seen
    }
}

impl StepText {
    /// What `co` has to see for it to be done; none for a step that a member marks.
    pub fn sight(&self) -> Option<Sight> {
        let (word, _) = self.0.split_once(':')?;
        Sight::ALL
            .into_iter()
            .find(|sight| word.eq_ignore_ascii_case(sight.word()))
    }
}

/// The steps of one row as their writer gives them, a line each, in the order they are done.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(try_from = "Vec<StepText>")]
pub struct StepList(Vec<StepText>);

/// A text that is no list of steps.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum NoSteps {
    /// A line is no step.
    #[error(transparent)]
    Step(#[from] NoStep),
    /// A line is too long.
    #[error("a step has at most {LONGEST} characters: {0}")]
    Long(StepText),
    /// Two lines say the same.
    #[error("two steps say the same: {0}")]
    Twice(StepText),
    /// A step stands above the first row's name.
    #[error("name the row on a line of its own above its steps: {0}")]
    Rowless(StepText),
    /// Two lists name one row.
    #[error("the steps of `{0}` are given twice")]
    RowTwice(String),
}

impl TryFrom<Vec<StepText>> for StepList {
    type Error = NoSteps;

    fn try_from(steps: Vec<StepText>) -> Result<StepList, NoSteps> {
        if let Some(long) = steps.iter().find(|step| step.0.chars().count() > LONGEST) {
            return Err(NoSteps::Long(long.clone()));
        }
        let again = |(at, step): &(usize, &StepText)| steps[..*at].contains(step);
        match steps.iter().enumerate().find(again) {
            Some((_, step)) => Err(NoSteps::Twice(step.clone())),
            None => Ok(StepList(steps)),
        }
    }
}

impl FromStr for StepList {
    type Err = NoSteps;

    /// A step for each line that is not empty, a list's `- ` before it left out.
    fn from_str(text: &str) -> Result<StepList, NoSteps> {
        let lines = text.lines().map(str::trim).filter(|line| !line.is_empty());
        let steps = lines.map(|line| line.strip_prefix("- ").unwrap_or(line).trim_start().parse::<StepText>());
        steps.collect::<Result<Vec<_>, _>>()?.try_into()
    }
}

/// The steps given for one row of a plan.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RowList {
    /// The row, by its short name.
    pub row: String,
    /// Its steps.
    pub steps: StepList,
}

/// The steps given for several rows of a plan: each row's name on a line, and below it its steps, each behind `- `.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RowLists(pub Vec<RowList>);

impl FromStr for RowLists {
    type Err = NoSteps;

    fn from_str(text: &str) -> Result<RowLists, NoSteps> {
        let mut rows: Vec<(String, Vec<StepText>)> = Vec::new();
        for line in text.lines().map(str::trim).filter(|line| !line.is_empty()) {
            let Some(step) = line.strip_prefix("- ") else {
                let row = line.trim_end_matches(':').to_owned();
                if rows.iter().any(|(named, _)| *named == row) {
                    return Err(NoSteps::RowTwice(row));
                }
                rows.push((row, Vec::new()));
                continue;
            };
            let step: StepText = step.trim_start().parse()?;
            match rows.last_mut() {
                Some((_, steps)) => steps.push(step),
                None => return Err(NoSteps::Rowless(step)),
            }
        }
        let list = |(row, steps): (String, Vec<StepText>)| {
            Ok(RowList {
                row,
                steps: steps.try_into()?,
            })
        };
        Ok(RowLists(rows.into_iter().map(list).collect::<Result<_, NoSteps>>()?))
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

    /// Marks what `co` sees of `row` in `task`: the first step that waits for a merge with the row's first merge, the
    /// second with its second, and likewise the others. The steps stand in the order they are done, so a member's own
    /// before such a step is done as well, and with the row's live end each one is.
    fn see(&mut self, task: &Task, row: &str) {
        for sight in Sight::ALL {
            let waiting: Vec<usize> = (0..self.0.len())
                .filter(|at| self.0[*at].text.sight() == Some(sight))
                .collect();
            if waiting.is_empty() {
                continue;
            }
            for (at, mark) in waiting.into_iter().zip(sight.seen(task, row)) {
                self.0[at].mark = Some(mark.clone());
                let before = self.0[..at].iter_mut();
                for step in before.filter(|step| sight == Sight::Live || step.text.sight().is_none()) {
                    step.mark.get_or_insert_with(|| mark.clone());
                }
            }
        }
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
    /// The task's log does not read.
    #[error(transparent)]
    Task(#[from] LoadError),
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
    /// Those of the task `task_id`, with the marks of their members and those that `co` sees by itself.
    pub fn of(tasks: &(impl Tasks + ?Sized), task_id: &str) -> Result<RowSteps, StepsError> {
        let mut rows = RowSteps::written(tasks, task_id)?;
        if !rows.0.is_empty() {
            let task = tasks.load(task_id)?;
            rows.0.iter_mut().for_each(|(row, steps)| steps.see(&task, row));
        }
        Ok(rows)
    }

    /// Those of the task `task_id` with the marks of its members alone, without a last line cut short.
    pub fn written(tasks: &(impl Tasks + ?Sized), task_id: &str) -> Result<RowSteps, StepsError> {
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
