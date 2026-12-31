//! Goes a stranger's way on a Mac: from the `co` program alone and an empty folder to a reviewed change on the main branch.
//!
//! The program and all it starts run under `scripts/stranger/sandbox.sb`, with a new home, no network, no `gh` and nothing
//! of the user's own home. `co start` alone runs outside, since it refuses whom a sandbox holds; the member that it becomes
//! is inside. Two members do the work: a developer takes the first task's row, commits, opens the change and merges it, a
//! reviewer gives the verdict. The developer's own verdict must not count.
//!
//! co keeps its state below the home that the user database names, so the user may have no company yet.

#![deny(dead_code)]
#![deny(missing_docs)]
#![deny(
    clippy::expect_used,
    clippy::panic,
    clippy::print_stderr,
    clippy::print_stdout,
    clippy::unwrap_used
)]

mod interrupt;
mod members;
mod proof;
mod stranger;

pub use interrupt::Interrupt;
pub use proof::Proof;
