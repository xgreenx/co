//! Who calls a function: the ways from a changed name up to the command, hook, duty, route or button that a person or a
//! program uses.

#![deny(dead_code)]
#![deny(missing_docs)]
#![deny(
    clippy::expect_used,
    clippy::panic,
    clippy::print_stderr,
    clippy::print_stdout,
    clippy::unwrap_used
)]

mod added;
mod analysed;
mod arguments;
mod build;
mod cases;
mod change;
mod checkout;
mod commands;
mod compiled;
mod doors;
mod fence;
mod fenced;
mod graph;
mod index;
mod join;
pub mod lists;
mod names;
mod page;
mod reaches;
mod reader;
mod rules;
mod scip;
mod script;
mod shelf;
mod source;
mod symbol;
mod testcode;
mod texts;
mod traces;
mod typescript;
mod uses;
mod walk;

pub use build::BuildError;
pub use fence::{
    Bounds,
    FenceError,
};
pub use index::Index;
pub use names::NameKind;
pub use reaches::{
    Answer,
    Asked,
    Caller,
    Changed,
    Entries,
    Entry,
    EntryTraces,
    Kind,
    Place,
    Reaches,
    Source,
    Step,
    Trace,
    Uncalled,
    WIDE,
    Way,
};
pub use reader::{
    Reader,
    Readers,
    Whose,
};
pub use scip::NotScip;
pub use shelf::{
    Missing,
    Shelf,
    ShelfError,
    TraceShelf,
};
pub use texts::Files;
pub use traces::{
    COUNTED,
    Count,
    Each,
    Pick,
    Traces,
};
pub use uses::{
    Beside,
    FileNames,
    Found,
    TooManyNames,
    Use,
    Used,
    Uses,
};
