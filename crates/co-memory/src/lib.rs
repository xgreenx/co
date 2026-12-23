//! The company's memory: the store of its facts and how it is searched, and the queues that feed it.
//!
//! A store is a [`FactFile`]: facts, each with its passage and its triggers, for the roles its [`FactScope`] names.
//! [`Search`] ranks passages by their meaning and their words.
//!
//! A memory a member finds wrong or out of date goes to the [`FlagQueue`], where it waits for the worker that settles
//! it. A candidate for the curated store reaches the curator's [`MemoryQueue`] with its [`Origin`]; a [`Writer`] asks
//! Claude models for its facts.

#![deny(dead_code)]
#![deny(missing_docs)]
#![deny(
    clippy::expect_used,
    clippy::panic,
    clippy::print_stderr,
    clippy::print_stdout,
    clippy::unwrap_used
)]

pub mod chat;
pub mod claude;
pub mod config;
pub mod fact;
pub mod fact_file;
pub mod fact_store;
pub mod flag;
pub mod intake;
pub mod memory_queue;
pub mod passage;
pub mod rank;
pub mod scope;
pub mod search;
pub mod tool_use;

pub use chat::{ChatError, ClaudeAnswer, ClaudeAsk, ClaudeRun, Model, ModelError};
pub use claude::ClaudeCli;
pub use config::MemoryToml;
pub use fact::{Cite, Fact, FactId, FactIdError, FactKind, Facts, Load, LoadError, SkillName, ToolQuery};
pub use fact_file::FactFile;
pub use fact_store::{FactStore, FactStoreError, NewFact, Passage, PassageOf};
pub use flag::{Closed, Entry, Flag, FlagError, FlagQueue, Flagged, Item, Outcome, Raised, Reason, ReasonError};
pub use intake::{CuratorIntake, MemoryFile, MemoryFolderError, MemoryFolders};
pub use intake::{Origin, OriginKind, OriginKindError, SourceRef, SourceRefError, SourceTime, SourceTimeError};
pub use memory_queue::{Memory, MemoryKey, MemoryQueue, MemoryQueueError, Ran, Writer, Written};
pub use passage::{Entity, Export, FactParts};
pub use rank::{Ranked, Scored, SearchError, Searcher};
pub use scope::{FactLevel, FactLevelError, FactRole, FactScope};
pub use search::{Backend, Search, SearchFiles};
pub use tool_use::ToolUseId;
