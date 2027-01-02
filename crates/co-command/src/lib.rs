//! The gh shim's login for each call, the owner's or the GitHub App's, the App's installation tokens, and
//! the reads that the daemon runs on the owner's login.

#![deny(dead_code)]
#![deny(missing_docs)]
#![deny(
    clippy::expect_used,
    clippy::panic,
    clippy::print_stderr,
    clippy::print_stdout,
    clippy::unwrap_used
)]

mod args;
pub mod aws;
pub mod count;
pub mod curl;
pub mod ghapp;
pub mod git;
pub mod laid;
pub mod lock;
pub mod names;
mod path;
pub mod push;
mod python;
pub mod reads;
pub mod shim;
