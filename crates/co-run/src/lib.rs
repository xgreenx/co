//! One queue for the builds and tests of a machine. A run is a process of its own and a file in one folder, which that
//! process alone writes: no program decides over the queue. A run whose lock is free has ended, however it ended.
#![deny(dead_code)]
#![deny(missing_docs)]

mod answer;
mod entry;
mod runs;
mod tree;
mod turn;

pub use answer::Results;
pub use entry::{End, Entry, Out, State, What};
pub use runs::{Place, Runs, RunsError, Seen};
pub use tree::{Files, TreeError};
pub use turn::{Stop, Turn, TurnError};
