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
mod branches;
mod change;
mod find;
mod foreign;
mod free;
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
pub use find::Find;
pub use free::{
    Free,
    NotRust,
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
