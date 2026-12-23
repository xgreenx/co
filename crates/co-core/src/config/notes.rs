//! `notes.toml`: where the notes' small tasks go, and the tasks whose texts stay with their members.

use regex::{Error as RegexError, Regex};
use serde::Deserialize;

use crate::ids::TaskId;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct NotesFile {
    pub(crate) task: String,
    pub(crate) closed: Vec<TaskId>,
}

/// Tasks whose texts no other member and no note's reader is shown.
#[derive(Clone, Debug)]
pub struct ClosedTasks(Vec<(TaskId, Regex)>);

impl ClosedTasks {
    pub(crate) fn of(tasks: Vec<TaskId>) -> Result<ClosedTasks, RegexError> {
        let named = |task: TaskId| {
            let number = task.as_str().trim_start_matches("T-").trim_start_matches('0');
            let named = Regex::new(&format!(r"(?i)\bt-?0*{number}(?:\D|$)"))?;
            Ok((task, named))
        };
        tasks.into_iter().map(named).collect::<Result<_, _>>().map(ClosedTasks)
    }

    /// The first of them `text` names: by its id, or as its folders and branches spell it, `t8`, `t8fix`.
    pub fn named(&self, text: &str) -> Option<&TaskId> {
        self.0
            .iter()
            .find(|(_, named)| named.is_match(text))
            .map(|(task, _)| task)
    }
}
