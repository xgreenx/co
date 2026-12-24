//! The operating system calls no safe crate offers, each behind a safe function with typed arguments, and the free space
//! of a disk. Each `unsafe` block carries a `// SAFETY:` line, which clippy requires.

#![deny(dead_code)]
#![deny(missing_docs)]
#![deny(
    clippy::expect_used,
    clippy::panic,
    clippy::print_stderr,
    clippy::print_stdout,
    clippy::unwrap_used
)]

#[cfg(target_os = "macos")]
mod notifications;
mod process;
mod session;
mod space;
mod thread;

#[cfg(target_os = "macos")]
pub use notifications::Notifications;
pub use process::{Entry, Process};
pub use session::NewSession;
pub use space::{Bytes, FreeSpace, OwnSpace};
pub use thread::ThisThread;
