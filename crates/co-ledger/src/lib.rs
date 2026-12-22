//! Decisions, the owner's needs list, reminders, lessons and notes.

#![deny(dead_code)]
#![deny(missing_docs)]
#![deny(clippy::panic, clippy::print_stderr, clippy::print_stdout, clippy::unwrap_used)]

mod blank;
mod day;
pub mod decisions;
pub mod lessons;
mod log;
pub mod needs;
pub mod notes;
pub mod reminders;
mod terms;
mod text;

pub use day::{Day, DayError};
pub use log::{Log, LogError};
pub use reminders::{Reminder, Reminders};
