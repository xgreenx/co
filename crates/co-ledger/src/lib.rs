//! Decisions, the owner's needs list, reminders, notes and gripes.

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
pub mod gripes;
mod guides;
mod likeness;
mod log;
pub mod needs;
pub mod notes;
mod projects;
pub mod reminders;
pub mod reviews;
mod signature;
pub mod stages;
mod terms;
mod text;
pub mod times;

pub use consents::{
    Consent,
    ConsentError,
};
pub use day::{
    Day,
    DayError,
};
pub use gripes::Gripes;
pub use guides::Guide;
pub use likeness::Likeness;
pub use log::LogError;
pub use projects::{
    Older,
    ProjectName,
    ProjectNameError,
    Projects,
};
pub use reminders::{
    Reminder,
    Reminders,
};
pub use signature::Signature;
pub use terms::Terms;
