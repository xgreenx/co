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

mod book;
mod call;
mod event;
mod room;
mod say;
mod socket;
mod thread;

pub use book::{Book, BookError, Noted};
pub use call::{APP_TOKEN, BOT_TOKEN, Slack, SlackCallError, SlackHost, SlackSelf};
pub use event::{Heard, Ignored};
pub use room::Room;
pub use say::{Spot, Unsaid, Utterance};
pub use socket::{Connection, ConnectionError, Delivery, Pushed};
pub use thread::{Remark, Speaker};
