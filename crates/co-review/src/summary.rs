//! How far a plan row is, as whoever worked on it last wrote it.

use std::fmt;

use co_core::{
    Refusal,
    Summed,
    TaskId,
};
use co_store::{
    order::Subtask,
    task::{
        Summary,
        Task,
        Tasks,
    },
};

use crate::company::{
    Company,
    CompanyError,
};

/// The newest summary of a plan row, as a member reads it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SummaryOf {
    row: Subtask,
    /// The name of the member who wrote it.
    by: String,
    summary: Summary,
}

impl SummaryOf {
    /// That of the row of `task_id` that `named` gives, in `tasks`; refused where nobody wrote one.
    pub fn read(
        tasks: &impl Tasks,
        task_id: &TaskId,
        named: &str,
    ) -> Result<SummaryOf, CompanyError> {
        let words: Vec<&str> = named.split_whitespace().collect();
        let task = tasks.load(task_id.as_str())?;
        let row = Company::one_row(task_id, &*tasks.plan(&task.id)?, &words)?;
        let row = Subtask {
            task: task_id.clone(),
            row: row.id().to_owned(),
        };
        let summary = SummaryOf::of(&task, &row).ok_or_else(|| {
            Refusal::new(format!(
                "nobody wrote a summary of row {} of {task_id}.",
                row.row
            ))
        })?;
        Ok(summary)
    }

    /// That of `row` of `task`; none where nobody wrote one.
    pub fn of(task: &Task, row: &Subtask) -> Option<SummaryOf> {
        let summary = task.summaries.get(&row.row)?;
        Some(SummaryOf {
            row: row.clone(),
            by: task.names.get(&summary.by).unwrap_or(&summary.by).clone(),
            summary: summary.clone(),
        })
    }
}

impl fmt::Display for SummaryOf {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let SummaryOf { row, by, summary } = self;
        write!(f, "{row}, {by} at {}:\n{}", summary.at, summary.text)
    }
}

impl Company<'_> {
    /// Writes how far this session's member is with the row of `task_id` that `named` gives, in place of what stood there;
    /// refused for a row that another took last.
    pub fn sum_up(
        &mut self,
        task_id: &TaskId,
        named: &str,
        text: &str,
    ) -> Result<Subtask, CompanyError> {
        let text = Company::worded(text, "say how far the row is.")?;
        self.clean(text)?;
        let words: Vec<&str> = named.split_whitespace().collect();
        let store = self.store;
        store.write(|write| {
            let task = write.load(task_id.as_str())?;
            let row = Company::one_row(task_id, &*write.plan(&task.id)?, &words)?;
            self.its_builder(&task, &row)?;
            let summed = Summed {
                row: row.id().to_owned(),
                text: text.to_owned(),
            };
            self.append(write, task_id.as_str(), summed.into(), None)?;
            Ok(Subtask {
                task: task_id.clone(),
                row: row.id().to_owned(),
            })
        })
    }
}
