//! `notes.toml`: where the notes' small tasks go, and the tasks whose texts stay with their members.

use regex::{
    Error as RegexError,
    Regex,
};
use serde::Deserialize;

use crate::ids::TaskId;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct NotesFile {
    pub(crate) task: String,
    pub(crate) closed: Vec<TaskId>,
}

/// Tasks whose texts no other member and no note's reader is shown.
#[derive(Clone, Debug, Default)]
pub struct ClosedTasks(Vec<(TaskId, Regex)>);

impl ClosedTasks {
    pub(crate) fn of(tasks: Vec<TaskId>) -> Result<ClosedTasks, RegexError> {
        let named = |task: TaskId| {
            let named = Regex::new(&format!(r"(?i)\bt-?0*{}(?:\D|$)", task.number()))?;
            Ok((task, named))
        };
        tasks
            .into_iter()
            .map(named)
            .collect::<Result<_, _>>()
            .map(ClosedTasks)
    }

    /// Each of them.
    pub fn ids(&self) -> impl Iterator<Item = &TaskId> {
        self.0.iter().map(|(task, _)| task)
    }

    /// The first of them `text` names: by its id, or as its folders and branches spell it, `t8`, `t8fix`.
    pub fn named(&self, text: &str) -> Option<&TaskId> {
        self.each_named(text).next()
    }

    /// Each of them that `text` names.
    pub fn each_named(&self, text: &str) -> impl Iterator<Item = &TaskId> {
        let named = self.0.iter().filter(|(_, named)| named.is_match(text));
        named.map(|(task, _)| task)
    }
}
