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
mod change;
mod contracts;
mod copies;
mod find;
mod growth;
mod kept;
mod lints;
mod project;
mod script;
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
pub use contracts::Declared;
pub use find::{
    Find,
    Found,
    Gap,
    LintName,
    Linted,
    Origin,
};
pub use kept::{
    Kept,
    KeptAnswer,
    KeptCheck,
    KeptError,
    KeptName,
    KeptPlace,
    KeptRules,
    KeptSaid,
    KeptStands,
    PlaceIn,
    RepoChecks,
};
pub use lints::{
    Bounds,
    Finds,
    Lint,
    LintMode,
    LintRules,
    LintsError,
    OverTree,
};
pub use project::Project;
pub use script::{
    Holder,
    Script,
    Unparsed,
};
pub use tree::Tree;
