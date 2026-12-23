//! What the owner's page shows of the company's tasks. Each route answers a manager alone, and leaves out whole every
//! record that names what `page.toml` lists.

#![deny(dead_code)]
#![deny(missing_docs)]
#![deny(
    clippy::expect_used,
    clippy::panic,
    clippy::print_stderr,
    clippy::print_stdout,
    clippy::unwrap_used
)]

pub mod day;
mod reader;
pub mod tasks;
