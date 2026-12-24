//! Member messages: posts, mailboxes, meetings, deliveries and each member's queue of asks, and
//! the list of what waits on the owner.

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
pub mod awaited;
pub mod button;
pub mod door;
pub mod envelope;
pub mod files;
pub mod members;
pub mod messages;
pub mod msg;
pub mod question;
pub mod queue;
pub mod send;
pub mod server;
mod stamp;
pub mod traffic;
pub mod underway;
pub mod word;
