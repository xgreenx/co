//! The changes `main` has and no version yet, each a note in a file of its own in `changes/`, so two requests never
//! meet; and the number of the version that tells them.
//!
//! A note is named `<what>.<section>.md`, its section one of `do`, `may` and `changed`, and holds list items as they
//! stand in `CHANGELOG.md`. A file of another name or shape is refused by whatever reads the notes.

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
mod log;
mod notes;
mod number;

pub use checkout::{
    Checkout,
    Refused,
};
pub use notes::Section;
pub use number::{
    NotDue,
    Number,
    Uncut,
    short,
};
