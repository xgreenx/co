//! The marks that a member has a message and says no more to it: `co msg taken`.

use std::{
    collections::VecDeque,
    time::Duration,
};

use co_core::At;
use serde::{
    Deserialize,
    Serialize,
};

use super::record::MessageId;
use crate::msg::acted::{
    Act,
    Missed,
};

/// A member's mark that it has a message. It ends the ask the message is in its queue, and marks any other. One by the
/// watcher takes its own ask back from whoever holds it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Taken {
    /// The message.
    pub id: MessageId,
    /// The member who has it.
    pub by: String,
    /// The member who sent it, or who stands for its sender since.
    pub to: String,
    /// When.
    pub at: At,
    /// The writes that ended it, on each thing it waited for; none for a mark the member gave itself.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub acts: Vec<Act>,
    /// What it waited for that can't come any more.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub missed: Vec<Missed>,
}

/// The marks of the last while in the order logged, which the senders are shown.
#[derive(Debug, Default)]
pub(crate) struct Marks(VecDeque<Taken>);

impl Marks {
    /// How long a sender is shown a mark.
    const SHOWN: Duration = Duration::from_secs(60 * 60);

    /// Folds `taken` in, in place of the same member's earlier mark on the message, and lets go of those no sender is
    /// shown at its moment.
    pub(crate) fn add(&mut self, taken: &Taken) {
        self.0
            .retain(|mark| (mark.id, &mark.by) != (taken.id, &taken.by));
        self.0.push_back(taken.clone());
        let since = taken.at - Marks::SHOWN;
        while self.0.front().is_some_and(|mark| mark.at < since) {
            self.0.pop_front();
        }
    }

    /// Those on `sender`'s messages that it is shown at `now`, in the order logged.
    pub(crate) fn of(&self, sender: &str, now: At) -> impl Iterator<Item = &Taken> {
        let since = now - Marks::SHOWN;
        self.0
            .iter()
            .filter(move |mark| mark.to == sender && mark.at >= since)
    }
}
