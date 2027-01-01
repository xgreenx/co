//! The rows that a pull request is for, over many tasks.

use crate::task::Of;
use co_core::NamesChange;

use super::Task;

/// Tasks, asked for the rows of a request.
pub trait Named<'t>: IntoIterator<Item = &'t Task> + Sized {
    /// Each open task that links or joined `pr`, with the rows it names for it: none where the link names no row.
    fn rows_for(
        self,
        pr: &impl NamesChange,
    ) -> impl Iterator<Item = (&'t Task, &'t [String])> {
        self.into_iter()
            .filter(|task| task.open())
            .filter(move |task| {
                task.prs.contains_key(pr)
                    || task.joined().any(|joined| task.is_one(pr, joined))
            })
            .map(move |task| (task, task.rows_of(pr, Of::Any)))
    }
}

impl<'t, T: IntoIterator<Item = &'t Task>> Named<'t> for T {}
