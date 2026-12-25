//! The task store, with one writer per file: the logs, the tasks and roster folded from them, the rows of a plan, the
//! board and the review queue over those, the index the daemon looks tasks up in, and the publisher of its commits to
//! origin.

#![deny(dead_code)]
#![deny(missing_docs)]
#![deny(
    clippy::expect_used,
    clippy::panic,
    clippy::print_stderr,
    clippy::print_stdout,
    clippy::unwrap_used
)]

pub mod board;
pub mod called;
pub mod index;
pub mod log;
pub mod origin;
pub mod page;
mod plan;
pub mod publish;
pub mod queue;
pub mod raised;
pub mod roster;
pub mod spec;
pub mod store;
pub mod task;
mod template;

pub use plan::{
    Became, Cell, Given, HandState, Label, Need, Needed, NoOwner, OffScale, Ordered, Outside, OwnerCell, Plan, Points,
    Row, RowState, Split, Stands, TableLine, Typed, Ungiven, Unstated, Untyped, Wait, Waits, What, unmarked,
};
pub use template::{Template, TemplateError};
