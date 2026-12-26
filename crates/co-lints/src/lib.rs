//! What clippy has no lint for, in any repository: each lint gives the places of a change that it asks about.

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
mod asks;
mod attributes;
mod change;
mod find;
mod foreign;
mod free;
mod lints;
mod nested;
mod since;
mod standing;
mod stored;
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
pub use find::{
    Find,
    Found,
    LintName,
    Linted,
};
pub use free::{
    Free,
    NotRust,
};
pub use lints::{
    Finds,
    Lint,
    LintMode,
    LintRules,
    LintsError,
};
pub use standing::{
    Judged,
    OnGitHub,
    Standing,
    Unread,
};
