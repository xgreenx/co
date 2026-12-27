//! The server of the owner's page. A proxy on this machine opens each connection to its Unix socket; it answers with the
//! page's files, gives a browser that is signed in what the daemon answers a closed
//! list of routes that only read, hands the daemon what that browser presses, and writes down what the page stumbled over.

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
mod body;
mod copies;
mod door;
mod entry;
mod follow;
mod question;
pub mod sample;
mod served;
mod server;
mod site;
mod speech;
mod stumble;
mod web_page;

pub use door::AtDoor;
pub use entry::{
    PageAddress,
    Tried,
};
pub use follow::PAGES;
pub use served::{
    PageSocket,
    Served,
};
pub use server::{
    CONNECTIONS,
    Server,
};
pub use web_page::{
    WebPage,
    WebPageError,
};
