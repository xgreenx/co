//! A small language of checks over the compiler's facts. A check says which places of the code it is about and what has
//! to hold there; the answer names each of them by file and line: it holds, it does not hold, or it is not known here,
//! with the reason. The same check on the same facts has the same answer.
//!
//! ```text
//! check every write goes to the home's own path
//! find call of Store::write
//! where not in Store::repair
//! must arg path from call of Home::path or after call of Store::checked
//! ```

#![deny(dead_code)]
#![deny(missing_docs)]
#![deny(
    clippy::expect_used,
    clippy::panic,
    clippy::print_stderr,
    clippy::print_stdout,
    clippy::unwrap_used
)]

mod answer;
pub mod facts;
mod names;
mod order;
mod origin;
mod program;
mod run;
mod text;
mod truth;

pub use answer::{
    Answer,
    Found,
    Meant,
};
pub use facts::{
    CrateFacts,
    Unread,
};
pub use program::Program;
pub use run::Refused;
pub use text::{
    Check,
    Misread,
    Wrong,
};
pub use truth::Truth;
