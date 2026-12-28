//! Records which functions of the workspace each test runs, in the programs that it starts too.
//!
//! The workspace is compiled with `rustc.sh`, which gives each function a counter and links in `name.c`. nextest starts each
//! test through [`Folder::run`], and [`Folder::record`] makes the record of all of them.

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
