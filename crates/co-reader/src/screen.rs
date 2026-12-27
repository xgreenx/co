//! What is left out of the members' texts before another member or the reader sees them.

use co_core::{
    Approvals,
    ClosedTasks,
};

/// Leaves out each text that holds a credential or names a closed task. It reads whole texts: half a credential, or a
/// text cut before the task's name, passes.
#[derive(Clone, Copy)]
pub struct Screen<'s> {
    /// The credentials.
    pub approvals: &'s Approvals,
    /// The closed tasks.
    pub closed: &'s ClosedTasks,
}

impl Screen<'_> {
    /// What stands for `text` where it may not be shown; none when it may.
    pub fn left_out(&self, text: &str) -> Option<String> {
        if let Some(leak) = self.approvals.note_secret(text) {
            return Some(format!("(left out: it holds a credential, {leak})"));
        }
        let task = self.closed.named(text)?;
        Some(format!(
            "(left out: it names {task}, which stays with its members)"
        ))
    }

    /// `text`, or what stands for it.
    pub fn shown(&self, text: String) -> String {
        self.left_out(&text).unwrap_or(text)
    }
}
