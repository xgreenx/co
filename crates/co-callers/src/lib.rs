//! Who calls a function: the ways from a changed name up to the command, hook, duty, route or button that a person or a
//! program uses.

#![deny(dead_code)]
#![deny(missing_docs)]
#![deny(
    clippy::expect_used,
    clippy::panic,
    clippy::print_stderr,
    clippy::print_stdout,
    clippy::unwrap_used
)]

mod reaches;

pub use reaches::{Answer, Asked, Changed, Entry, Kind, Place, Reaches, Step, Way};
