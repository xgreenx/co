//! The server of the owner's page. A proxy on this machine opens each connection to its Unix socket; it answers with the
//! page's files, which are compiled in, gives a browser that the daemon's door let in what the daemon answers a closed
//! list of routes that only read, and hands the daemon what that browser presses.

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
mod door;
mod files;
mod follow;
mod question;
mod server;
mod site;

pub use door::AtDoor;
pub use follow::PAGES;
pub use server::{CONNECTIONS, Server};
pub use site::{Proxy, Site};
