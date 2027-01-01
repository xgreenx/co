//! The company's memory: how texts are searched, the looks for what fits a member's step, and the settings of a member's note.
//!
//! [`Search`] ranks passages by their meaning and their words. [`finder`] runs a look beside the work and keeps what it found
//! until a hook hands it over.

#![deny(dead_code)]
#![deny(missing_docs)]
#![deny(
    clippy::expect_used,
    clippy::panic,
    clippy::print_stderr,
    clippy::print_stdout,
    clippy::unwrap_used
)]

pub mod config;
pub mod described;
pub mod finder;
mod model;
pub mod rank;
pub mod search;

pub use config::{
    LooksToml,
    MemoryToml,
};
pub use model::{
    Model,
    Pooling,
};
pub use rank::{
    Ranked,
    Scored,
    SearchError,
};
pub use search::{
    Backend,
    Passage,
    Search,
    SearchFiles,
};
