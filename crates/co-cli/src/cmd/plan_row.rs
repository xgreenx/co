//! `co plan row`: one row of a task's plan, changed or added, without the rest of the file.

use clap::{ArgGroup, Args, Subcommand};
use co_core::{Refusal, TaskId};
use co_review::company::Company;
use co_review::plan::Planned;
use co_review::plan_row::RowWrite;
use co_review::split::SplitAnswer;
use co_store::NewCell;
use co_store::order::Subtask;

use crate::cmd::msg::BodyFile;

/// What `co plan` writes beside a whole file.
#[derive(Debug, Subcommand)]
pub enum PlanPart {
    /// write one row of plan.md over the plan as it stands: some of its cells, more text, or a new row below another; the
    /// checks of the whole file hold (its manager or team lead)
    Row(PlanRowArgs),
}

/// `co plan row <task>/<row>`.
#[derive(Debug, Args)]
#[command(group = ArgGroup::new("what").required(true).multiple(true))]
pub struct PlanRowArgs {
    /// the row, such as T-0001/Menu
    pub row: Subtask,
    /// a cell by its column, once for each: state=open, points=3, "after=Fee, T-0002 Page"; an empty text empties it
    #[arg(long = "set", value_name = "column=text", group = "what")]
    pub cells: Vec<NewCell>,
    /// more text at the end of the row's first cell; of a new row, all of its text behind its name, which `co`
    /// writes itself
    #[arg(long, value_name = "text", group = "what")]
    pub add: Option<String>,
    /// write a new row, right below this one of the same plan
    #[arg(long, value_name = "row", requires = "add")]
    pub below: Option<String>,
    /// where the row is new or split anew: why no other split delivers sooner in solid quality, as `co plan` takes it
    #[arg(long, value_name = "path")]
    pub split_file: Option<BodyFile>,
}

impl PlanRowArgs {
    /// Writes the row through `co`: its task, and what was written.
    pub fn write(self, co: &mut Company<'_>) -> Result<(TaskId, Planned), Refusal> {
        let split = self.split_file.as_ref().map(BodyFile::read).transpose()?;
        let split = split.as_deref().map_or(SplitAnswer::Missing, SplitAnswer::Given);
        let Subtask { task, row } = self.row;
        let write = RowWrite {
            row: &row,
            below: self.below.as_deref(),
            cells: &self.cells,
            more: self.add.as_deref(),
        };
        let planned = co.plan_row(&task, write, split)?;
        Ok((task, planned))
    }
}
