//! Finds places in a repository's Rust source where a type would keep a caller from a mistake. It reads the source and
//! builds nothing. What it knows of a repository's types it learns from that repository.

pub mod names;
pub mod rust_file;

pub use names::{Names, Swap};
pub use rust_file::RustFile;
