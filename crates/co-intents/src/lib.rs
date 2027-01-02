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
//!
//! A check has one line `find`, and lines `where` and `must` that all have to hold. A name is the end of a path, `*` in
//! it stands for any one name, and a name that the code has not is refused.
//!
//! | Places | |
//! |---|---|
//! | `call of F` | each call of a function, also by its trait, and each place that hands it on |
//! | `make of T` | each place that makes a struct or an enum's variant |
//! | `way out of F` | each place that sets what a function answers |
//! | `match on E` | each place that branches by an enum of ours |
//!
//! | Asked | It holds where |
//! |---|---|
//! | `in F` | the place stands in the function |
//! | `arg A from call of F`, `arg A from field T::f` | the argument or the field `A`, by its name or its number from 1, is made of that on every way; what goes into a value on the way to it counts |
//! | `after call of F` | `F` ran before on every way, in the function or in whatever calls it. That it ran, not how it ended: a `?` that leaves because `F` failed is behind it too |
//! | `maybe after call of F` | `F` ran before on some way |
//! | `by ?` | a `?` leaves the function there |
//! | `out of a loop` | the way out comes from inside a loop |
//! | `names every variant` | no variant is left to the rest; one that is named with an `if` counts as named |
//!
//! `not` stands before one of them: of a value and of what ran before it asks that it is so on no way. `or` stands between
//! them. What the facts do not tell is never counted as a yes or a no.
//! They hold no code that a `cfg` leaves out, tests only where they were built, and they do not show what a shared cell or
//! lock was given. A check ends at its [`Bound`], and what it has not reached by then is not known. Only where the
//! time ends it before its steps do may another run answer more, and the answer says that it is not finished.
//!
//! Once a function is handed on, whatever runs one that the code does not name there may run it: a function out of a
//! field or a list, behind `dyn`, in a `Drop`, an operator, an iterator, a future or a value made at its first use. A
//! question about `after` is then not known behind it. Nor is it behind a call of an async function of ours: that makes a
//! future, and the facts do not tell whether somebody waited for it. Four ways are not seen, and an answer does not count them:
//!
//! - what a panic hook, a signal handler or `atexit` runs
//! - what a thread that was started elsewhere runs meanwhile
//! - a function in a private field of another crate's type, where the type does not show it
//! - that an async function of another crate runs only where somebody waits for it: its call counts as its run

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
mod bound;
pub mod facts;
mod names;
mod order;
mod origin;
mod program;
mod run;
mod text;
mod truth;
mod unnamed;

pub use answer::{
    Answer,
    Found,
    Meant,
};
pub use bound::Bound;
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
