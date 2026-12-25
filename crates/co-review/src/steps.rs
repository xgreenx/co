//! The steps in which a row of a plan is built: who writes them, how many there are, and who says that one is done.

use co_core::{At, MANAGER, Refusal, TEAM_LEAD};
use co_store::called::called;
use co_store::order::Subtask;
use co_store::steps::{RowStep, RowSteps, StepList, StepRow, Steps};
use co_store::store::Write;
use co_store::task::{TaskFile, Tasks as _};
use co_store::{Plan, Points};

use crate::company::{Company, CompanyError};

/// The steps of a row after a write.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stepped {
    /// The steps as they stand.
    pub steps: Steps,
    /// Those that were done and are no longer among them.
    pub lost: Vec<RowStep>,
}

impl Company<'_> {
    /// Writes `list` as the steps of `row`, for one of its owners or the task's team lead or manager. A step whose text
    /// stays keeps its mark.
    pub fn write_steps(&mut self, row: &Subtask, list: StepList) -> Result<Stepped, CompanyError> {
        let store = self.store;
        store.write(|write| {
            let points = self.stepped_row(write, row)?;
            let wanted = StepList::wanted(points);
            if !wanted.contains(&list.iter().len()) {
                return Err(Refusal::new(format!(
                    "{} steps for {row}: a row of its size has {} to {}, the last of them how one sees that it works",
                    list.iter().len(),
                    wanted.start(),
                    wanted.end()
                ))
                .into());
            }
            for step in list.iter() {
                self.clean(&step.to_string())?;
            }
            let before = RowSteps::of(&*write, row.task.as_str())?;
            let before = before.of_row(&row.row).cloned().unwrap_or_default();
            let lost = before.undone_by(&list).cloned().collect();
            let line = StepRow::written(At::from(write.now()), &self.session.id, &row.row, list);
            Ok(Stepped {
                steps: self.add_step(write, row, line)?,
                lost,
            })
        })
    }

    /// Marks the step of `row` that a reader counts as `number` as done, for the same writers.
    pub fn step_done(&mut self, row: &Subtask, number: usize) -> Result<Stepped, CompanyError> {
        let store = self.store;
        store.write(|write| {
            self.stepped_row(write, row)?;
            let steps = RowSteps::of(&*write, row.task.as_str())?;
            let steps = steps.of_row(&row.row).ok_or_else(|| {
                Refusal::new(format!(
                    "{row} has no steps yet: write them with `co plan steps {row} --body-file -`, a line each"
                ))
            })?;
            let step = steps
                .numbered(number)
                .ok_or_else(|| Refusal::new(format!("{row} has {} steps, and no step {number}", steps.all())))?;
            let line = StepRow::done(At::from(write.now()), &self.session.id, &row.row, &step.text);
            Ok(Stepped {
                steps: self.add_step(write, row, line)?,
                lost: Vec::new(),
            })
        })
    }

    /// The steps of `row` as they stand, for any reader; empty where nobody wrote any.
    pub fn steps_of(&self, row: &Subtask) -> Result<Steps, CompanyError> {
        let store = self.store;
        store.load(row.task.as_str())?;
        let plan = Plan::from(store.text(row.task.as_str(), TaskFile::Plan)?.as_str());
        plan.one_row(&row.row).map_err(Refusal::of)?;
        let steps = RowSteps::of(&**store, row.task.as_str())?;
        Ok(steps.of_row(&row.row).cloned().unwrap_or_default())
    }

    /// How much work the row `named` is, for whoever may write its steps.
    fn stepped_row(&self, write: &Write<'_>, named: &Subtask) -> Result<Option<Points>, CompanyError> {
        let task = write.load(named.task.as_str())?;
        if !task.open() {
            return Err(Refusal::new(format!("{} is closed; its rows stay as they are.", task.id)).into());
        }
        let row = Plan::from(write.text(&task.id, TaskFile::Plan)?.as_str())
            .one_row(&named.row)
            .map_err(Refusal::of)?;
        let staff = self.staff()?;
        let own = self.member_of(&task, &staff).unwrap_or(&self.session.id);
        let leads = matches!(self.role(&task, &staff), Some(TEAM_LEAD | MANAGER));
        if !leads && !row.owned_by(task.name_of(own, &staff)) {
            return Err(Refusal::new(format!(
                "the steps of {named} are written by its owner or the {:#}: its owner cell reads '{}'.",
                called(TEAM_LEAD),
                row.owner
            ))
            .into());
        }
        Ok(row.points)
    }

    fn add_step(&self, write: &mut Write<'_>, row: &Subtask, line: StepRow) -> Result<Steps, CompanyError> {
        write.add_task_rows(row.task.as_str(), &[line], "steps")?;
        let steps = RowSteps::of(&*write, row.task.as_str())?;
        Ok(steps.of_row(&row.row).cloned().unwrap_or_default())
    }
}
