//! The company's memory: how texts are searched, and the queues of what members say of it.
//!
//! [`Search`] ranks passages by their meaning and their words. A memory a member finds wrong or out of date goes to the
//! [`FlagQueue`], where it waits for the worker that settles it. A candidate for the curated store reaches the curator's
//! [`MemoryQueue`] with its [`Origin`].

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
pub mod intake;
pub mod memory_queue;
pub mod rank;
pub mod scope;
pub mod search;
pub mod tool_use;

pub use config::MemoryToml;
pub use fact::{FactId, FactIdError};
pub use flag::{Closed, Entry, Flag, FlagError, FlagQueue, Flagged, Item, Outcome, Raised, Reason, ReasonError};
pub use intake::{CuratorIntake, MemoryFile, MemoryFolderError, MemoryFolders};
pub use intake::{Origin, OriginKind, OriginKindError, SourceRef, SourceRefError, SourceTime, SourceTimeError};
pub use memory_queue::{Memory, MemoryKey, MemoryQueue, MemoryQueueError};
pub use rank::{Ranked, Scored, SearchError, Searcher};
pub use scope::{FactLevel, FactLevelError};
pub use search::{Backend, Passage, Search, SearchFiles};
pub use tool_use::ToolUseId;
