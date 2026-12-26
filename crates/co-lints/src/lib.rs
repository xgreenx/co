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
mod branches;
mod change;
mod find;
mod foreign;
mod free;
mod lints;
mod project;
mod script;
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
pub use project::Project;
pub use script::{
    Script,
    Unparsed,
};
pub use standing::{
    Judged,
    OnGitHub,
    Standing,
    Unread,
};
