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
pub mod rank;
pub mod search;
pub mod tool_use;

pub use config::MemoryToml;
pub use rank::{Ranked, Scored, SearchError, Searcher};
pub use search::{Backend, Passage, Search, SearchFiles};
pub use tool_use::ToolUseId;
