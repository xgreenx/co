//! What the owner's page shows of the company's tasks and of what its members learned. Each route answers any caller
//! on the daemon's socket, and leaves out whole every record that names what `page.toml` lists.

#![deny(dead_code)]
#![deny(missing_docs)]
#![deny(
    clippy::expect_used,
    clippy::panic,
    clippy::print_stderr,
    clippy::print_stdout,
    clippy::unwrap_used
)]

pub mod day;
pub mod decisions;
pub mod deploys;
pub mod disk;
pub mod features;
pub mod follow;
pub mod gripes;
pub mod history;
pub mod link;
pub mod look;
pub mod machine;
pub mod mail;
pub mod members;
pub mod merges;
pub mod notes;
pub mod place;
pub mod plans;
mod reader;
pub use reader::HiddenTasks;
pub mod review;
pub mod roles;
pub mod rows;
pub mod runs;
pub mod seen;
pub mod stream;
pub mod stumble;
pub mod switches;
pub mod table;
pub mod talk;
pub mod tasks;
pub mod waits;
pub mod wishes;
pub mod work;
pub mod written;

use co_core::TaskId;
use serde::{
    Deserialize,
    Serialize,
};

/// Which task's: the question of a route about one task.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OneTask {
    /// The task.
    pub task: TaskId,
}
