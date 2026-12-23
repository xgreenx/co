//! The company's memory: how texts are searched, and the queue of what members find wrong in it.
//!
//! [`Search`] ranks passages by their meaning and their words. A memory a member finds wrong or out of date goes to the
//! [`FlagQueue`], where it waits for the worker that settles it.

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
pub mod fact;
pub mod flag;
pub mod rank;
pub mod search;
pub mod tool_use;

pub use config::MemoryToml;
pub use fact::{FactId, FactIdError};
pub use flag::{Closed, Entry, Flag, FlagError, FlagQueue, Flagged, Item, Outcome, Raised, Reason, ReasonError};
pub use rank::{Ranked, Scored, SearchError, Searcher};
pub use search::{Backend, Passage, Search, SearchFiles};
pub use tool_use::ToolUseId;
