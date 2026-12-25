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

mod consents;
mod day;
pub mod decisions;
mod guides;
mod log;
pub mod needs;
pub mod notes;
mod projects;
pub mod reminders;
mod signature;
mod terms;
mod text;

pub use consents::{Consent, ConsentError};
pub use day::{Day, DayError};
pub use guides::Guide;
pub use log::LogError;
pub use projects::{ProjectName, ProjectNameError, Projects};
pub use reminders::{Reminder, Reminders};
pub use signature::Signature;
pub use terms::Terms;
