//! The licence texts of all code of others inside the `co` program.
//!
//! The crates are those cargo links for a target, by each `Cargo.lock`, into the program and into every clippy that it
//! carries, whose sources `clippy/fetch.sh` brought before. For each it takes every licence file of its package and every
//! comment in its sources that holds a copyright line, and the notices of Rust's own library from the toolchain.
//! `licences/crates.toml` holds the licences a crate may name and the crates without a licence file. A crate that names
//! another licence, a text that is missing and a line of `crates.toml` that fits no crate are refused.

#![deny(dead_code)]
#![deny(missing_docs)]
#![deny(
    clippy::expect_used,
    clippy::panic,
    clippy::print_stderr,
    clippy::print_stdout,
    clippy::unwrap_used
)]

mod checkout;
mod html;
mod package;
mod table;

pub use checkout::{
    Checkout,
    Missing,
};
