//! The reader of one note: a read-only Claude session whose only tools are fixed look-ups in the company's
//! repositories, the owner's decisions, the commands' help and pull requests. It says whether a member who follows the
//! note today is led right, or in one sentence why not. A second reader has no tool at all: it turns a visitor's bug
//! report into fixed fields. For questions from outside the team there are look-ups of their own, over listed sources.

#![deny(dead_code)]
#![deny(missing_docs)]
#![deny(
    clippy::expect_used,
    clippy::panic,
    clippy::print_stderr,
    clippy::print_stdout,
    clippy::unwrap_used
)]

mod config;
mod look;
mod reading;
mod report;
mod screen;
mod server;
mod session;
mod sources;

pub use config::{FILE, ReaderToml};
pub use look::{Call, LookError, World};
pub use reading::{Answer, Change, Check, Hit, Judged, Mended, Session, Turned, Unproved, Verdict};
pub use report::{NOT_SAID, ReportError, ReportReader, Summary, Told};
pub use screen::Screen;
pub use server::{Looks, Server};
pub use session::{Asked, Opened, ReadError, Reader};
pub use sources::{Files, Page, Request, Shelf, ShelfLooks};
