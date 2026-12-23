//! The server of the owner's page. A proxy on this machine opens each connection to its Unix socket; it answers with the
//! page's files, which are compiled in.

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
mod files;
mod server;

pub use server::{CONNECTIONS, Server};
