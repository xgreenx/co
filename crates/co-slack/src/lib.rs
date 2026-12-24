//! The company's application in Slack: the connection its events come through, who is in a place, and the record of
//! each message. Slack is asked with the tokens in the application's own folder, and nobody else reads that folder.

#![deny(dead_code)]
#![deny(missing_docs)]
#![deny(
    clippy::expect_used,
    clippy::panic,
    clippy::print_stderr,
    clippy::print_stdout,
    clippy::unwrap_used
)]

mod attendant;
mod book;
mod call;
mod door;
mod event;
mod mind;
mod missed;
mod news;
mod queue;
mod room;
mod run;
mod say;
mod socket;
mod team;
mod thread;

pub use attendant::{Attendant, Unsettled};
pub use book::{Book, BookError, Noted};
pub use call::{APP_TOKEN, BOT_TOKEN, Slack, SlackCallError, SlackHost, SlackSelf, SlackTokens};
pub use door::{
    CancelRoute, Cancels, Door, Doorkeeper, HandRoute, NEWS_WAIT, NewsRoute, RulesRoute, SettingsRoute, ShelfRoute,
};
pub use event::{Heard, Ignored};
pub use mind::{ChatQuestion, Mind};
pub use missed::MISSED;
pub use news::NEWS;
pub use room::Room;
pub use run::Patience;
pub use say::{Spot, Unsaid, Utterance};
pub use socket::{Connection, ConnectionError, Delivery, Pushed};
pub use team::{
    Cancelled, ChatAsker, ChatTask, Handover, News, NewsId, NewsKind, TaskNews, TaskNewsKind, Team, TeamShut,
};
pub use thread::{Remark, Speaker};
