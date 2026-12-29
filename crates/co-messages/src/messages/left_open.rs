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
    inbox::Ask,
    mailroom::Mailroom,
    record::MessageId,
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

impl fmt::Display for Owed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "\n{} from {}:", self.id, self.from)?;
        self.text
            .lines()
            .try_for_each(|line| write!(f, "\n> {line}"))
    }
}

/// What a member left open by message, which nobody else ends for it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeftOpen {
    /// Its asks that nobody answered yet.
    pub asks: Vec<MessageId>,
    /// The asks that it read and has not answered, parked ones too, the oldest first.
    pub owed: Vec<Owed>,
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
        })?;
        if !self.owed.is_empty() {
            f.write_str("\nAsks that you read and have not answered:")?;
        }
        self.owed.iter().try_for_each(|owed| owed.fmt(f))
    }
}

impl Mailroom {
    /// Whether no message needs what `member` knows: it read no ask that it still owes an answer to, parked or not, it
    /// waits for no answer to an ask of its own, and no answer waits to be read.
    pub fn at_rest(&self, member: &str) -> bool {
        let owes = |to: &str, ask: &Ask| to == member && ask.read.is_some();
        let asks = self.open_asks();
        let mut asks = asks.iter();
        !asks.any(|(to, ask)| ask.sent.sender == member || owes(to, ask))
            && !self.inbox(member).unread().any(|sent| sent.answer)
    }

    /// Whether `member` has done all that reached it: no message rings it, and it read no ask that it neither answered nor
    /// parked. Its own asks may wait for others.
    pub fn has_done(&self, member: &str) -> bool {
        self.inbox(member).load() == 0
    }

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
        let read = asks
            .iter()
            .filter(|(to, ask)| *to == member && ask.read.is_some());
        let mut owed: Vec<Owed> = read
            .map(|(_, Ask { sent, .. })| Owed {
                id: sent.id,
                from: sent.name.clone(),
                text: sent.text.clone(),
            })
            .collect();
        owed.sort_unstable_by_key(|owed| owed.id);
        LeftOpen {
            asks: own,
            owed,
            holds: self.holds_of(member),
            reviews: calls.into_iter().any(|(_, ask)| {
                ask.read.is_some() && self.review_ask(&ask.sent).is_some()
            }),
        }
    }
}
