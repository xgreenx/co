//! Checks of a live system: each value read beside the one it is to show, one line per value. Every read is a `get`, a
//! `describe` or a list, and none is of a Secret.

#![deny(dead_code)]
#![deny(missing_docs)]
#![deny(
    clippy::expect_used,
    clippy::panic,
    clippy::print_stderr,
    clippy::print_stdout,
    clippy::unwrap_used
)]

mod cluster;
mod config;
mod json;
mod registry;
mod report;
mod session_browser;

pub use config::{LiveToml, Place};
pub use report::{Report, Unread, Value};
pub use session_browser::SessionBrowser;
