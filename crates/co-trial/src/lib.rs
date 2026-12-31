//! Tries a change as the versions that may serve would try it before they install it, in any project with releases on
//! GitHub. The project's `trial.toml` says how; without one nothing is tried.
//!
//! A version that is no pre-release went live: it may serve, and so may each newer one.

#![deny(dead_code)]
#![deny(missing_docs)]
#![deny(
    clippy::expect_used,
    clippy::panic,
    clippy::print_stderr,
    clippy::print_stdout,
    clippy::unwrap_used
)]

mod github;
mod project;
mod setting;

pub use github::GitHub;
pub use project::{
    Project,
    Refused,
    Tried,
};
pub use setting::{
    InProject,
    NoPath,
    Setting,
};
