//! The task store, with one writer per file: the logs, the tasks and roster folded from them, the rows of a plan, the
//! board and the review queue over those, the index the daemon looks tasks up in, a list of
//! things by their ids, and the publisher of its commits to origin;
//! and the settings that a service takes anew.

#![deny(dead_code)]
#![deny(missing_docs)]
#![deny(
    clippy::expect_used,
    clippy::panic,
    clippy::print_stderr,
    clippy::print_stdout,
    clippy::unwrap_used
)]

pub mod action;
pub mod assignments;
pub mod board;
pub mod by_id;
pub mod called;
pub mod chain;
pub mod difference;
pub mod exchanges;
pub mod fresh_reviews;
pub mod goal;
pub mod hooks;
pub mod index;
pub mod large_row;
pub mod log;
pub mod order;
pub mod origin;
pub mod page;
mod plan;
pub mod publish;
pub mod queue;
pub mod raised;
pub mod roster;
pub mod settings;
pub mod spec;
pub mod stamp;
pub mod steps;
pub mod store;
pub mod task;
mod template;
pub mod worked_on;

pub use plan::{
    Comes,
    DROPPED,
    Does,
    Edited,
    Joint,
    Judged,
    Label,
    Lack,
    LastMover,
    LastPlanned,
    Mover,
    Movers,
    Need,
    Needed,
    NewCell,
    NewCellError,
    Next,
    NoOwner,
    NoState,
    OffScale,
    OrderWord,
    Outside,
    OwnerCell,
    OwnerWords,
    Plain,
    Plan,
    Points,
    RISK,
    Requested,
    Risk,
    RiskError,
    Row,
    RowChange,
    RowError,
    RowRequest,
    RowState,
    SHARES,
    Served,
    Share,
    ShareError,
    Stage,
    Stands,
    StateCell,
    Stood,
    TableLine,
    Touch,
    Typed,
    Unjudged,
    Untyped,
    Wait,
    Waits,
    What,
    WordLack,
    holds_name,
    unmarked,
};
pub use template::{
    Template,
    TemplateError,
};
