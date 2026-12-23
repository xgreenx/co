//! The task store, with one writer per file: the logs, the tasks, roster and orbits folded from them, the board and the
//! review queue over those, the index the daemon looks tasks up in, and the publisher of its commits to origin.

#![deny(dead_code)]
#![deny(missing_docs)]
#![deny(
    clippy::expect_used,
    clippy::panic,
    clippy::print_stderr,
    clippy::print_stdout,
    clippy::unwrap_used
)]

pub mod board;
pub mod index;
pub mod lookup;
pub mod orbit;
pub mod page;
pub mod publish;
pub mod queue;
pub mod roster;
pub mod store;
pub mod task;
