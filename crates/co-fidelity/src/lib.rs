//! Whether the role agents load the owner's personality cards and work by the owner's rules, from their transcripts and
//! the task store.

#![deny(dead_code)]
#![deny(missing_docs)]
#![deny(
    clippy::expect_used,
    clippy::panic,
    clippy::print_stderr,
    clippy::print_stdout,
    clippy::unwrap_used
)]

pub mod agents;
pub mod judge;
pub mod report;
pub mod threads;
