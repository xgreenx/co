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
mod branches;
mod change;
mod copies;
mod find;
mod foreign;
mod free;
mod growth;
mod lints;
mod nested;
mod project;
mod script;
mod since;
mod solidity;
mod standing;
mod stored;
mod taken;
mod tree;
mod untested;
mod words;

pub use apart::{
    Answers,
    Handed,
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
    OverTree,
};
pub use project::Project;
pub use script::{
    Script,
    Unparsed,
};
pub use solidity::{
    InContracts,
    Solidity,
    Switched,
    Texts,
};
pub use standing::{
    Judged,
    OnGitHub,
    Standing,
    Unread,
};
pub use tree::Tree;
