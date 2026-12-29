//! The operating system calls no safe crate offers, each behind a safe function with typed arguments, the free space of a
//! disk, the bytes that files take, how far a program steps back, what a thread and the process ask of the system, the lock of a file, a regular file by
//! its path, a folder of the user's own and one held open. Each `unsafe` block carries a `// SAFETY:` line, which clippy
//! requires.

#![deny(dead_code)]
#![deny(missing_docs)]
#![deny(
    clippy::expect_used,
    clippy::panic,
    clippy::print_stderr,
    clippy::print_stdout,
    clippy::unwrap_used
)]

mod behind;
mod file;
mod folder;
mod load;
mod lock;
#[cfg(target_os = "macos")]
mod notifications;
mod process;
mod session;
mod size;
mod space;
mod thread;
mod used;

pub use behind::Behind;
pub use file::{
    OpenedFile,
    PlainFile,
};
pub use folder::{
    OwnFolder,
    PlainFolder,
};
pub use load::Load;
pub use lock::FileLock;
#[cfg(target_os = "macos")]
pub use notifications::Notifications;
pub use process::{
    Entry,
    LSOF,
    Process,
    Spent,
};
pub use session::NewSession;
pub use size::Size;
pub use space::{
    Bytes,
    FreeSpace,
    OwnSpace,
};
pub use thread::ThisThread;
pub use used::Used;
