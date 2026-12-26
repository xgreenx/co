//! The open tasks and rows that ask for much the same as a new task's goal.

use std::fmt;

use co_ledger::Likeness;
use co_store::{
    Label,
    goal::Goal,
    store::Write,
    task::{
        TaskFile,
        Tasks as _,
    },
};

use crate::company::{
    Company,
    CompanyError,
};

/// So many near tasks and rows are shown of a new task.
const SHOWN: usize = 3;

/// The open tasks and rows that a new task's goal is near to, the nearest first.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct NearTasks(Vec<Near>);

/// An open task, or an open row of one, that a new task's goal is near to.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Near {
    /// The task, `T-0001`, or the row, `T-0001/Menu`.
    id: String,
    /// What it is called: the task's title, or the row's name.
    says: String,
}

impl NearTasks {
    /// Whether the goal is near none.
    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl Company<'_> {
    /// The open tasks and their open rows that `goal` is near to, in `write`. The tasks whose texts stay with their
    /// members are passed over, as at a new row.
    pub(crate) fn near_tasks(
        &self,
        write: &Write<'_>,
        goal: &Goal,
    ) -> Result<NearTasks, CompanyError> {
        let closed = self.build.closed_tasks()?;
        let mut standing = Vec::new();
        let mut texts = vec![goal.sentences()];
        for task in write.tasks()?.tasks {
            if !task.open() || closed.named(&task.id).is_some() {
                continue;
            }
            if let Some(goal) = Goal::of(&write.text(&task.id, TaskFile::Intake)?) {
                texts.push(goal.sentences());
                standing.push(Near {
                    id: task.id.clone(),
                    says: task.title.clone(),
                });
            }
            for row in write.plan(&task.id)?.open_rows() {
                texts.push(row.sentences());
                standing.push(Near {
                    id: format!("{}/{}", task.id, row.id()),
                    says: Label::from(row.label.as_str()).name,
                });
            }
        }
        // The new goal stands first, so each other text's place is one after its own in `standing`.
        let near = Likeness::of(&texts).near(0);
        let near = near
            .into_iter()
            .take(SHOWN)
            .filter_map(|at| standing.get(at - 1).cloned());
        Ok(NearTasks(near.collect()))
    }
}

impl fmt::Display for NearTasks {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for Near { id, says } in &self.0 {
            writeln!(f, "- {id}: {says}")?;
        }
        Ok(())
    }
}
