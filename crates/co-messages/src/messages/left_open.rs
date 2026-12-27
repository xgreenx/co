//! What a member left open in the mailroom, whatever its conversation still remembers.

use std::fmt;

use co_core::{
    PullRequestRef,
    WATCHER,
};
use serde::{
    Deserialize,
    Serialize,
};

use super::{
    mailroom::Mailroom,
    record::MessageId,
};

/// What a member left open by message, which nobody else ends for it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeftOpen {
    /// Its asks that nobody answered yet.
    pub asks: Vec<MessageId>,
    /// The pull requests it keeps from merging, each with why.
    pub holds: Vec<(PullRequestRef, String)>,
    /// Whether it read a call for a review that it gave no verdict on yet.
    pub reviews: bool,
}

/// As the sentences that end a text to the member; empty where nothing is.
impl fmt::Display for LeftOpen {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if !self.asks.is_empty() {
            let asks: Vec<String> = self.asks.iter().map(MessageId::to_string).collect();
            write!(
                f,
                " Your asks that nobody answered yet: {}.",
                asks.join(", ")
            )?;
        }
        self.holds.iter().try_for_each(|(pr, why)| {
            write!(
                f,
                " You keep {pr} from merging until your `co pr unhold {pr}`: {}",
                why.trim()
            )
        })
    }
}

impl Mailroom {
    /// What `member`, by its session, left open.
    pub fn left_open(&self, member: &str) -> LeftOpen {
        let asks = self.open_asks();
        let own = asks.iter().filter(|(_, ask)| ask.sent.sender == member);
        let mut own: Vec<MessageId> = own.map(|(_, ask)| ask.sent.id).collect();
        own.sort_unstable();
        own.dedup();
        let calls = asks
            .iter()
            .filter(|(to, ask)| *to == member && ask.sent.sender == WATCHER);
        LeftOpen {
            asks: own,
            holds: self.holds_of(member),
            reviews: calls.into_iter().any(|(_, ask)| {
                ask.read.is_some() && self.review_ask(&ask.sent).is_some()
            }),
        }
    }
}
