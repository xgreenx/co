//! Member messages: posts, mailboxes, meetings, deliveries and each member's queue of asks.

#![deny(dead_code)]
#![deny(missing_docs)]
#![deny(
    clippy::expect_used,
    clippy::panic,
    clippy::print_stderr,
    clippy::print_stdout,
    clippy::unwrap_used
)]

pub mod answer;
pub mod envelope;
pub mod members;
pub mod messages;
pub mod msg;
pub mod queue;
pub mod send;
pub mod server;
