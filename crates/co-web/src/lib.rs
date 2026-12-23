//! The server of the owner's page. A proxy on this machine opens each connection to its Unix socket; it answers with the
//! page's files, which are compiled in, and with what the daemon answers a closed list of routes that only read.

#![deny(dead_code)]
#![deny(missing_docs)]
#![deny(
    clippy::expect_used,
    clippy::panic,
    clippy::print_stderr,
    clippy::print_stdout,
    clippy::unwrap_used
)]

mod answer;
mod copies;
mod files;
mod follow;
mod question;
mod server;

pub use follow::PAGES;
pub use server::{CONNECTIONS, Server};
