//! A process by its pid and when it started.

use serde::{
    Deserialize,
    Serialize,
};

use rustix::process::{
    Pid as RawPid,
    Signal,
    kill_process_group,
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

    /// Kills it with the group that it leads, where it runs: a later process that got its pid stays.
    pub fn kill_group(&self) {
        if self.runs()
            && let Some(group) = RawPid::from_raw(self.pid.0)
        {
            // It fails only where nobody of the group is left.
            kill_process_group(group, Signal::KILL).ok();
        }
    }
}
