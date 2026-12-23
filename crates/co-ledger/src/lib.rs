//! Decisions, the owner's needs list, reminders and notes.

#![deny(dead_code)]
#![deny(missing_docs)]
#![deny(
    clippy::expect_used,
    clippy::panic,
    clippy::print_stderr,
    clippy::print_stdout,
    clippy::unwrap_used
)]

mod blank;
mod day;
pub mod decisions;
mod log;
pub mod needs;
pub mod notes;
pub mod reminders;
mod signature;
mod terms;
mod text;

pub use day::{Day, DayError};
pub use log::{Log, LogError};
pub use reminders::{Reminder, Reminders};
pub use signature::Signature;
