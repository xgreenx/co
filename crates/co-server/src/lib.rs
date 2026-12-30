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
mod server;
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
pub use server::{
    Answer,
    Server,
    ServerError,
};
pub use table::{
    Made,
    Name,
    NoName,
    NoPattern,
    NoSum,
    Own,
    Pattern,
    RepositoryRow,
    ServerTable,
    Source,
    Sum,
    TableError,
    Tool,
    Toolchain,
    Unpack,
    User,
};
