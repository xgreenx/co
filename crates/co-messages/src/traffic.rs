//! Who wrote to whom and who waits for whom, for the owner's page: `msg.traffic`, which carries no word of a message.

use std::time::Duration;

use co_core::{
    At,
    MemberName,
    TaskId,
    daemon::Route,
};
use serde::{
    Deserialize,
    Serialize,
};

use crate::envelope::{
    Kind,
    MessageId,
};

/// `msg.traffic`: the open asks and the messages of the last two days.
pub struct TrafficRoute;

impl TrafficRoute {
    /// How far back it answers.
    pub const WINDOW: Duration = Duration::from_secs(48 * 60 * 60);
    /// The most messages one answer holds.
    pub const MOST: usize = 2_000;
}

impl Route for TrafficRoute {
    const NAME: &'static str = "msg.traffic";
    type Ask = Start;
    type Answer = Moves;
    const WRITES: bool = false;
}

/// Where the messages of an answer begin.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Start {
    /// With the first at this moment or later.
    Since(At),
    /// With the first logged after this one, the last of the answer before; the whole [`TrafficRoute::WINDOW`] where
    /// that one is out of it. The asks that are [`Waits::Old`] are counted alone, since they change seldom.
    After(MessageId),
    /// As [`Start::Since`], without the asks: for a caller that `page.stream` tells of each.
    MessagesSince(At),
    /// As [`Start::After`], without the asks and their number.
    MessagesAfter(MessageId),
}

impl Start {
    /// The message after which they begin; none where a moment says it.
    pub(crate) fn last(self) -> Option<MessageId> {
        match self {
            Start::After(last) | Start::MessagesAfter(last) => Some(last),
            Start::Since(_) | Start::MessagesSince(_) => None,
        }
    }

    /// Whether the answer tells of the open asks.
    pub(crate) fn asks(self) -> bool {
        match self {
            Start::Since(_) | Start::After(_) => true,
            Start::MessagesSince(_) | Start::MessagesAfter(_) => false,
        }
    }
}

/// What `msg.traffic` answers. A message that names what the page never shows is left out, and so is each that answers
/// it, follows it or hands it on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Moves {
    /// The open asks, however old, by the member that owes the answer: every one, but for those counted in `older`; none
    /// for a caller that asks for the messages alone.
    pub asks: Vec<OpenAsk>,
    /// How many that are [`Waits::Old`] an answer to [`Start::After`] leaves out; none where `asks` lists them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub older: Option<usize>,
    /// The messages, in the order logged, at most [`TrafficRoute::MOST`].
    pub messages: Vec<Moved>,
    /// Whether more are logged after the last of them.
    pub more: bool,
}

/// One message that went from a member to others: an ask, an answer or an offer, since a notice moves nobody.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Moved {
    /// The message.
    pub id: MessageId,
    /// When it was logged.
    pub at: At,
    /// Its sender.
    pub from: MemberName,
    /// Whom it reached.
    pub to: Vec<MemberName>,
    /// What it is.
    pub kind: Kind,
    /// The message it answers or hands on, else the one it follows.
    pub re: Option<MessageId>,
    /// The first task its text names.
    pub task: Option<TaskId>,
}

/// An ask nobody has answered or handed on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenAsk {
    /// The ask.
    pub id: MessageId,
    /// Since when it waits.
    pub since: At,
    /// Who waits for the answer.
    pub from: MemberName,
    /// Who owes it.
    pub to: MemberName,
    /// When that member first read it.
    pub read: Option<At>,
    /// Whether the review of a pull request answers it.
    pub review: bool,
    /// How it stands.
    pub state: Waits,
    /// The first task its text names.
    pub task: Option<TaskId>,
}

/// How an open ask stands with the member that owes its answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Waits {
    /// It is in the member's queue.
    Waiting,
    /// The member parked it until an event that has not come.
    Parked,
    /// It is older than the ask gate, which stands: it keeps no turn of the member's from ending.
    Old,
}
