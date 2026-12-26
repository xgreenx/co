//! One row of a task's plan, changed or added by its lead: written under the store's lock over the plan as it stands
//! there, by the checks of a write of the whole file.

use co_core::{
    Refusal,
    TaskId,
};
use co_store::{
    NewCell,
    Plan,
    RowError,
    steps::{
        GivenSteps,
        RowList,
    },
    task::Tasks as _,
};

use crate::{
    company::{
        Company,
        CompanyError,
    },
    plan::{
        HandFile,
        Planned,
        Rewrite,
    },
    split::SplitAnswer,
};

/// What is written of one row.
#[derive(Clone, Copy, Debug)]
pub struct RowWrite<'a> {
    /// The row's id.
    pub row: &'a str,
    /// The row a new one stands below; none for a change of one that is there.
    pub below: Option<&'a str>,
    /// Its new cells.
    pub cells: &'a [NewCell],
    /// What comes behind the text of its first cell; of a new row, that text.
    pub more: Option<&'a str>,
    /// The steps in which it is built, where they come with it.
    pub steps: Option<&'a GivenSteps>,
}

impl RowWrite<'_> {
    /// The plan `held` with it.
    fn over(&self, held: &str) -> Result<String, Refusal> {
        let plan = Plan::from(held);
        let Some(below) = self.below else {
            return plan
                .with_cells_of(self.row, self.cells, self.more)
                .map_err(Refusal::of);
        };
        if !matches!(
            plan.one_row(self.row),
            Err(RowError::Named { found: 0, .. })
        ) {
            return Err(Refusal::new(format!(
                "the plan has a row `{}`: without --below its cells change, and a new row takes another name",
                self.row
            )));
        }
        let more = self.more.ok_or_else(|| {
            Refusal::new(format!(
                "say with --add what `{}` is: a new row needs a sentence",
                self.row
            ))
        })?;
        let label = format!("{}: {more}", self.row);
        let text = plan
            .with_row_below(below, &label, self.cells)
            .map_err(Refusal::of)?;
        Ok(text)
    }
}

impl Company<'_> {
    /// Writes one row of the plan of `task`, for its manager or team lead.
    pub fn plan_row(
        &mut self,
        task: &TaskId,
        row: RowWrite<'_>,
        split: SplitAnswer<'_>,
    ) -> Result<Planned, CompanyError> {
        let store = self.store;
        let steps = row.steps.map(|steps| RowList {
            row: row.row.to_owned(),
            steps: steps.clone(),
        });
        fn over<'t>(
            task: &'t TaskId,
            text: &'t str,
            split: SplitAnswer<'t>,
            steps: &'t [RowList],
        ) -> Rewrite<'t> {
            Rewrite {
                task_id: task,
                file: HandFile::Plan,
                text,
                base: None,
                same: &[],
                split,
                steps,
            }
        }
        let steps = steps.as_slice();
        let text = row.over(&store.text(task.as_str(), HandFile::Plan.file())?)?;
        let known = self.known_for(&over(task, &text, split, steps))?;
        let planned = store.write(|write| {
            let held = write.text(task.as_str(), HandFile::Plan.file())?;
            self.written(
                write,
                &over(task, &row.over(&held)?, split, steps),
                known.clone(),
            )
        });
        planned.map_err(|error| self.counted(error))
    }
}
