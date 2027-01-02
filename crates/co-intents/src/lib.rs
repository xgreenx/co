//! A small language of checks over the compiler's facts. A check says which places of the code it is about and what has
//! to hold there; the answer names each of them by file and line: yes, no, or can't tell, with the reason. The same check
//! on the same facts has the same answer.
//!
//! ```text
//! check every write goes to the home's own path
//! find  call of Store::write
//! where not in Store::repair
//! must  arg path from call of Home::path or after call of Store::checked gave Ok
//! ```
//!
//! A check has one line `find`, any number of lines `where`, which all have to hold for a place that is meant, and one or
//! more lines `must`. A name is the end of a path, `*` in it stands for any one name, and a name that the code has not is
//! refused. A step is `call of F`, `make of T`, `set of T.f` or `read of T.f`, the same wherever it stands.
//!
//! | Places | |
//! |---|---|
//! | a step | each place that does it; a function that is handed on counts as called |
//! | `way out of F` | each place that sets what a function answers |
//! | `match on E` | each place that branches by an enum of ours |
//! | `fn F` | the function itself; of a trait's function each one that stands for it |
//!
//! | Asked | Every way … |
//! |---|---|
//! | `after <step>` | … to the place has done the step: that it ran, not how it ended, nor for what |
//! | `after call of F gave Ok` | … came through that case of its answer: `Ok`, `Err`, `None`, `true`, `Ok(true)`, a variant |
//! | `then <step>` | … from the place onwards does it; one that fails early counts too |
//! | `in F`, `in crates/x/` | … comes through the function; the place lies in that folder |
//! | `in a loop` | … runs in a loop; of a way out: it leaves one |
//! | `arg A from <source>` | … makes the argument or the field `A`, by its name or its number from 1, of that in all its parts: a step, `const C` or `a fixed value`. A named constant counts by its name and by its value, and so does the same value written out, where the constant is of ours and one number or text |
//! | `an error` | the way out is a failure |
//! | `result lost`, `result handed on` | the failure in the call's answer is dropped or replaced; it goes to the caller |
//! | `names every case`, `names every case of E` | the branch leaves none to the rest; the function names each |
//! | `reads every field of T` | the function reads each |
//!
//! A case is followed through a `?`, a `match`, `is_ok` and their like, and into functions of ours: one that answers `Ok` only
//! where `F` gave its case stands for `F` by its own `Ok`.
//!
//! `not` before one asks that no way does it, and `maybe` that one does. `or` stands between two in one line: steps before
//! a place and `in F` are joined on each way, others are read apart. `here` behind `after` or `then` leaves out whatever
//! runs the function. A value of which only a part is from there is a no for `not`, and is not known otherwise.
//!
//! An answer is followed into a tuple, a struct and a variant, and into functions of ours. A borrow of it, a copy and what
//! `is_ok`, `==` and their like say of it have to be looked at on each way too; one on which a log line is switched off is a
//! way. What is put into a list that the function made, taken by a closure or given to a function that no rule is about is
//! not known.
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
mod closures;
mod deeds;
pub mod facts;
mod fate;
mod lent;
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
    NotRead,
    Outcome,
    Shown,
    Told,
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
