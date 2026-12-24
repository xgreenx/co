//! The open questions of a task, as its close asks for them.

use co_core::{QuestionId, Refusal, TaskId};

use crate::holds::Untold;

/// Who tells the questions of a task that nobody ended.
pub trait Questions {
    /// The open questions of `task`. An error where nobody tells them, and then the task stays open.
    fn open(&self, task: &TaskId) -> Result<Vec<QuestionId>, Refusal>;
}

impl Questions for Untold {
    fn open(&self, task: &TaskId) -> Result<Vec<QuestionId>, Refusal> {
        Err(Refusal::new(format!(
            "whether {task} has an open question is not known here."
        )))
    }
}
