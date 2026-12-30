//! The rented machine for builds and tests: what it needs, what it lacks, and how it is set up.

#![deny(dead_code)]
#![deny(missing_docs)]
#![deny(
    clippy::expect_used,
    clippy::panic,
    clippy::print_stderr,
    clippy::print_stdout,
    clippy::unwrap_used
)]

mod folder;
mod host;
mod needs;
mod setup;
mod table;

pub use folder::{
    FolderError,
    ServerFolder,
};
pub use host::{
    HostKey,
    Login,
    NoHostKey,
    NoLogin,
};
pub use needs::{
    Need,
    Needs,
};
pub use setup::{
    Answer,
    Setup,
    SetupError,
};
pub use table::{
    Made,
    Name,
    NoName,
    NoPattern,
    Own,
    Pattern,
    RepositoryRow,
    ServerTable,
    Source,
    TableError,
    Tool,
    Toolchain,
    Unpack,
    User,
};
