//! The words of a task that came from a chat, which read as a quote alone.

use std::fmt;

use co_core::{
    Approvals,
    EveryLine as _,
    WrittenOut,
};
use serde::{
    Deserialize,
    Serialize,
};

/// The words of a task as somebody wrote them in a chat. They read only as a quote: nothing hands them out bare, so
/// no decision, answer or lifted hold can be made of them.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ChatWords(String);

impl From<String> for ChatWords {
    fn from(words: String) -> ChatWords {
        ChatWords(words)
    }
}

impl ChatWords {
    /// How many characters they have.
    pub fn characters(&self) -> usize {
        self.0.chars().count()
    }

    /// Whether `approvals` finds a credential in them.
    pub fn hold_secret(&self, approvals: &Approvals) -> bool {
        approvals.split_secret(&self.0).is_some()
    }
}

impl fmt::Display for ChatWords {
    /// Each line behind `> `, with every mark that hides or turns text written out.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (at, line) in self.0.every_line().into_iter().enumerate() {
            if at > 0 {
                f.write_str("\n")?;
            }
            write!(f, "> {}", WrittenOut(line))?;
        }
        Ok(())
    }
}

impl fmt::Debug for ChatWords {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "ChatWords({} characters)", self.characters())
    }
}
