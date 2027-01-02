//! One row of a task's plan, changed or added by its lead: written under the store's lock over the plan as it stands
//! there, by the checks of a write of the whole file.

use co_core::{
    Refusal,
    TaskId,
};
use co_store::{
    NewCell,
    Plan,
    RISK,
    Row,
    RowError,
    SHARES,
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
    worded::WordAnswer,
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
    /// The columns that this may add to a table without them.
    const ADDED: [&str; 2] = [SHARES, RISK];

    /// The plan `held` with each of [`RowWrite::ADDED`] in the table that the row stands in, where this writes that cell.
    fn widened(&self, held: &str) -> Result<String, Refusal> {
        let added = RowWrite::ADDED.into_iter();
        let mut written =
            added.filter(|added| self.cells.iter().any(|cell| cell.heading == *added));
        written.try_fold(held.to_owned(), |text, heading| {
            Plan::from(text.as_str())
                .with_column(self.below.unwrap_or(self.row), heading)
                .map_err(Refusal::of)
        })
    }

    /// Those of [`RowWrite::ADDED`] that this writes a cell of, as a text names them.
    fn added(&self) -> String {
        let written =
            |added: &&str| self.cells.iter().any(|cell| cell.heading == **added);
        let added = RowWrite::ADDED.into_iter().filter(|added| written(added));
        added
            .map(|added| format!("`{added}`"))
            .collect::<Vec<_>>()
            .join(" or ")
    }

    /// The row as it reads in the plan `held` with this.
    pub fn row_over(&self, held: &str) -> Result<Row, Refusal> {
        let text = self.over(&self.widened(held)?)?;
        Plan::from(text.as_str())
            .one_row(self.row)
            .map_err(Refusal::of)
    }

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
        word: WordAnswer<'_>,
    ) -> Result<Planned, CompanyError> {
        let store = self.store;
        let steps = row.steps.map(|steps| RowList {
            row: row.row.to_owned(),
            steps: steps.clone(),
        });
        let file = HandFile::Plan.file();
        let text = row.over(&row.widened(&store.text(task.as_str(), file)?)?)?;
        let rewrite = Rewrite {
            task_id: task,
            file: HandFile::Plan,
            text: &text,
            base: None,
            same: &[],
            split,
            word,
            steps: steps.as_slice(),
        };
        let file_now = store.text(task.as_str(), file)?;
        if row.widened(&file_now)? != file_now && self.edited_plan(&rewrite)?.is_some() {
            return Err(Refusal::new(format!(
                "plan.md of {task} was edited past `co plan`, and this adds the column {} to it: write the whole plan \
                 with `co plan` first, then this row.",
                row.added()
            ))
            .into());
        }
        let known = self.known_for(&rewrite)?;
        let planned = store.write(|write| {
            // A write of its own: with the new column every line of the table reads otherwise, and only this row is new.
            let wide = |held: &str| Ok::<_, CompanyError>(row.widened(held)?);
            let (_, held) =
                write.replace(task.as_str(), file, wide, HandFile::Plan.name())?;
            let text = &row.over(&held)?;
            let rewrite = Rewrite { text, ..rewrite };
            let planned = self.written(write, &rewrite, known.clone())?;
            let planned = self.says_shares(task, planned)?;
            self.says_risk(write, task, planned)
        });
        planned.map_err(|error| self.counted(error))
    }
}
