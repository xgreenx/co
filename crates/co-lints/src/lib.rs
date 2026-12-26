//! What clippy has no lint for: a free function whose first parameter is an object, in any Rust repository.

#![deny(dead_code)]
#![deny(missing_docs)]
#![deny(
    clippy::expect_used,
    clippy::panic,
    clippy::print_stderr,
    clippy::print_stdout,
    clippy::unwrap_used
)]

mod free;
mod standing;
mod taken;

pub use free::{Free, NotRust};
pub use standing::{Judged, NoReason, OnGitHub, Standing, Stays, Unread};
