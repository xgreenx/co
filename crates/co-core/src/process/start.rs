//! A process by its pid and when it started.

use serde::{
    Deserialize,
    Serialize,
};

use super::Pid;

/// A process by its pid and when it started, as `ps -o lstart` prints it and claude records it: a pid the kernel gave
/// to a later process has another start.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProcessStart {
    /// Its pid.
    pub pid: Pid,
    /// When it started.
    pub started: String,
}

impl ProcessStart {
    /// Whether it runs.
    pub fn runs(&self) -> bool {
        self.pid.read().is_some_and(|proc| proc.start() == *self)
    }
}
