//! The company's memory: how texts are searched, and the settings of a member's note.
//!
//! [`Search`] ranks passages by their meaning and their words.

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
mod model;
pub mod rank;
pub mod search;

pub use config::MemoryToml;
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
