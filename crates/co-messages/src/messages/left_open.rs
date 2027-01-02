//! What a member left open in the mailroom, whatever its conversation still remembers.

use std::fmt;

use serde::{
    Deserialize,
    Serialize,
};

use super::record::{
    MessageId,
    Sent,
};

/// An ask that a member read and has not answered, as its next conversation reads it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Owed {
    /// The ask.
    pub id: MessageId,
    /// Who sent it, by the name that its recipients read.
    pub from: String,
    /// Its words.
    pub text: String,
}

impl From<&Sent> for Owed {
    fn from(sent: &Sent) -> Owed {
        Owed {
            id: sent.id,
            from: sent.name.clone(),
            text: sent.text.clone(),
        }
    }
}

impl fmt::Display for Owed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "\n{} from {}:", self.id, self.from)?;
        self.text
            .lines()
            .try_for_each(|line| write!(f, "\n> {line}"))
    }
}
