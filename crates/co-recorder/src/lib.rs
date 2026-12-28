//! Records which functions of the workspace each test runs, in the programs that it starts too.
//!
//! Each function of the workspace is compiled with a counter, and `name.c` is linked in. nextest starts each test through
//! [`Folder::run`], and [`Folder::record`] makes the record of all of them.
//!
//! Linux alone has the limit that carries a test's number to the programs it starts.

#![cfg(target_os = "linux")]
#![deny(dead_code)]
#![deny(missing_docs)]
#![deny(
    clippy::expect_used,
    clippy::panic,
    clippy::print_stderr,
    clippy::print_stdout,
    clippy::unwrap_used
)]

mod counts;
mod folder;
mod list;
mod places;
mod recorder;

pub use counts::{
    Counts,
    CountsError,
};
pub use folder::{
    Folder,
    RecordError,
};
pub use list::List;
pub use places::{
    Places,
    PlacesError,
};
pub use recorder::Recorder;
