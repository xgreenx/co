//! The tokens each company task used and what for, per UTC day and priced at each vendor's API list price, and how long
//! it was in progress per step: from its members' Claude Code transcripts and subagents, Kimi Code session logs and
//! launcher records; and what each member's jobs of a model spent, those of `co agent` and of the looks for memories, from the log
//! each job adds to. The daemon's [`Tally`]
//! reads each log as it grows and keeps what it read, so an answer reads only the lines added since the last.

#![deny(dead_code)]
#![deny(missing_docs)]
#![deny(
    clippy::expect_used,
    clippy::panic,
    clippy::print_stderr,
    clippy::print_stdout,
    clippy::unwrap_used
)]

pub mod document;
pub mod headless;
pub mod job;
mod json;
mod kept;
pub mod ledger;
pub mod lines;
mod live;
pub mod log;
mod mail;
pub mod prices;
pub mod refs;
pub mod reviews;
mod spend;
pub mod tally;
pub mod tokens;
pub mod transcript;
pub mod turn;
mod wire;

pub use document::{
    Ask,
    Document,
    UsageRoute,
};
pub use headless::{
    Fault,
    Headless,
    HeadlessEnd,
    Prompt,
    SignedIn,
    Uncached,
};
pub use job::{
    JobSpend,
    Jobs,
};
pub use kept::READS;
pub use prices::Prices;
pub use reviews::{
    Reviewed,
    Verdicts,
};
pub use spend::TurnLine;
pub use tally::{
    Places,
    Tally,
};
pub use tokens::Tokens;
