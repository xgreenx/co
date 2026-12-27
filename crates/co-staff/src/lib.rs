//! Staff members and the card each reads at start, the harness that runs their sessions, the doorbell that rings a
//! session's inbox, the wake that resumes a down member's session headless, and the small agent a member hands a
//! narrow job.

#![deny(dead_code)]
#![deny(missing_docs)]
#![deny(
    clippy::expect_used,
    clippy::panic,
    clippy::print_stderr,
    clippy::print_stdout,
    clippy::unwrap_used
)]

pub mod agent;
pub mod architect;
pub mod card;
pub mod doorbell;
pub mod harness;
pub mod judge;
pub mod profile;
pub mod servers;
pub mod sources;
pub mod staff;
pub mod wake;
pub mod wakes;
