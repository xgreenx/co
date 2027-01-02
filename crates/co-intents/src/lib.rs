//! A small language of checks over the compiler's facts. A check says which places of the code it is about and what has
//! to hold there; the answer names each of them by file and line: yes, no, or can't tell, with the reason. The same check
//! on the same facts has the same answer.
//!
//! What the facts do not tell is never counted as a yes or a no. A check ends at its [`Bound`], and what it has not reached
//! by then is not known. Only where the time ends it before its steps do may another run answer more, and the answer says
//! that it is not finished.
//!
//! Once a function is handed on, whatever runs one that the code does not name there may run it: a function out of a
//! field or a list, behind `dyn`, in a `Drop`, an operator, an iterator, a future or a value made at its first use. Behind
//! such a call a question about `after` or `then` is a [`Truth::DoesNotHoldUnless`] where one way lacks the step but for
//! it, and a [`Truth::HoldsUnless`] where all else is known to hold.
//!
//! An async function runs where an `.await` waits for it, not where it is called: that counts for a step, for the place of
//! a call and for the case and the value of an answer. A future that goes elsewhere is not known: one for which nobody
//! waits there, that is handed on, as to a `spawn`, or that runs beside another, as in a `select!`.
//!
//! Seven ways are not seen, and an answer does not count them:
//!
//! - that a future is dropped at an `.await` before its end: what stands behind that does not run then
//! - what a panic hook, a signal handler or `atexit` runs
//! - what a thread that was started elsewhere runs meanwhile
//! - that a field is set with the whole of what it lies in, as by `*tip = Tip { .. }`
//! - that a field is changed by the caller to whom its function hands a borrow of it
//! - a function in a private field of another crate's type, where the type does not show it
//! - that an async function of another crate runs only where somebody waits for it: its call counts as its run
//!
//! # The language
#![doc = include_str!("words.md")]
#![deny(dead_code)]
#![deny(missing_docs)]
#![deny(
    clippy::expect_used,
    clippy::panic,
    clippy::print_stderr,
    clippy::print_stdout,
    clippy::unwrap_used
)]

mod above;
mod answer;
mod awaits;
mod bound;
mod cases;
mod change;
mod closures;
mod compared;
mod deeds;
pub mod facts;
mod fate;
mod groups;
mod lent;
mod names;
mod order;
mod origin;
mod program;
mod put;
mod run;
mod text;
mod truth;
mod typed;
mod unnamed;

pub use answer::{
    Answer,
    Found,
    Gone,
    Meant,
    Named,
    NotRead,
    Outcome,
    Remark,
    Shown,
    Told,
};
pub use bound::Bound;
pub use change::{
    Came,
    Change,
    Differs,
    Replaced,
    Stands,
    Touched,
    TouchedFile,
};
pub use facts::{
    CrateFacts,
    Unread,
    Unseen,
    Why,
};
pub use groups::Groups;
pub use program::Program;
pub use run::Refused;
pub use text::{
    Check,
    Misread,
    Wrong,
};
pub use truth::Truth;

/// The language as whoever writes a check reads it: what can be asked, an example of each, and all its words.
pub const WORDS: &str = include_str!("words.md");
