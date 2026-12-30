//! What a member has in hand: what it ends before it sleeps, and by what it stays when a smaller company keeps fewer.

use std::fmt;

use co_core::At;
use serde::{
    Deserialize,
    Serialize,
};

use super::Rest;
use crate::order::Subtask;

/// What a member has in hand now.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct InHand {
    /// The rows that it took and still writes.
    pub rows: Vec<Subtask>,
    /// Whether a pull request of its is open.
    pub request: bool,
    /// How many asks it read and still owes an answer to, a review among them.
    pub asks: usize,
    /// When the oldest ask was sent that it has not read.
    pub unread: Option<At>,
    /// The rows to work on now that a plan means for it and that it has not taken. They are not in its hands.
    pub meant: Vec<Subtask>,
}

/// How near a member is to its work, the nearest first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Nearness {
    /// It writes a row.
    Writes,
    /// Its request is open, or it owes an answer.
    Owes,
    /// It has nothing in hand.
    Free,
}

impl InHand {
    /// Whether it holds nothing.
    pub fn is_empty(&self) -> bool {
        self.nearness() == Nearness::Free
    }

    /// Whether nothing is left that its member ends before `rest` holds: an ask sent later waits for the rest's end.
    pub fn is_done(&self, rest: &Rest) -> bool {
        let unread = self.unread.filter(|sent| *sent <= rest.at);
        InHand {
            unread,
            ..self.clone()
        }
        .is_empty()
    }

    /// How near its member is to its work.
    pub fn nearness(&self) -> Nearness {
        match self {
            InHand { rows, .. } if !rows.is_empty() => Nearness::Writes,
            InHand { request: true, .. } => Nearness::Owes,
            InHand { asks: 1.., .. } => Nearness::Owes,
            InHand {
                unread: Some(_), ..
            } => Nearness::Owes,
            InHand { .. } => Nearness::Free,
        }
    }
}

impl fmt::Display for InHand {
    /// `T-0001/Menu, an open request, 2 asks to answer`; empty where it holds nothing.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut parts: Vec<String> = self.rows.iter().map(Subtask::to_string).collect();
        if self.request {
            parts.push("an open request".to_owned());
        }
        match self.asks {
            0 => {}
            1 => parts.push("an ask to answer".to_owned()),
            asks => parts.push(format!("{asks} asks to answer")),
        }
        if self.unread.is_some() {
            parts.push("an ask to read".to_owned());
        }
        f.write_str(&parts.join(", "))
    }
}
