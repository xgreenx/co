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

mod apart;
mod change;
mod foreign;
mod free;
mod standing;
mod taken;

pub use apart::{
    Answers,
    Program,
    ReadError,
    Reader,
    Sides,
};
pub use change::{
    Added,
    Edited,
};
pub use free::{
    Free,
    NotRust,
};
pub use standing::{
    Judged,
    OnGitHub,
    Standing,
    Unread,
};
