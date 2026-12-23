//! Task actions: assignments, plan rows, routes, steps, PR links, verdicts, blocks and run leases.

#![deny(dead_code)]
#![deny(missing_docs)]
#![deny(
    clippy::expect_used,
    clippy::panic,
    clippy::print_stderr,
    clippy::print_stdout,
    clippy::unwrap_used
)]

pub mod block;
pub mod change;
pub mod company;
pub mod decided;
pub mod diff;
pub mod findings;
pub mod learned;
pub mod link;
pub mod live;
pub mod merge;
pub mod plan;
pub mod program;
pub mod run;
pub mod state;
pub mod step;
pub mod take;
pub mod verdict;
