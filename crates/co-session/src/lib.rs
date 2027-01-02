//! A Claude session's transcript: its prompts, cuts, places and the context a compaction starts. Which sessions a
//! member runs, and whether each is alive, are co-core's session records.

#![deny(dead_code)]
#![deny(missing_docs)]
#![deny(
    clippy::expect_used,
    clippy::panic,
    clippy::print_stderr,
    clippy::print_stdout,
    clippy::unwrap_used
)]

mod added;
mod backwards;
pub mod call;
pub mod calls;
mod content;
mod context;
pub mod conversation;
pub mod course;
pub mod cuts;
pub mod in_view;
pub mod last;
mod loose;
pub mod mark;
pub mod place;
pub mod prompt;
pub mod refusal;
pub mod session;
pub mod shown;
mod started;
pub mod steps;
pub mod stood;
pub mod summon;
pub mod tools;
pub mod transcript;
pub mod turns;
pub mod typed;

pub use added::Added;
pub use content::Content;
pub use context::{
    Call,
    ContextSize,
};
