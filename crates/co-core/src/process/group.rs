//! The end of a process group.

use std::process::Child;

use rustix::process::{
    Pid,
    Signal,
    kill_process_group,
};

/// The leader of a process group.
pub trait LeadsGroup {
    /// Kills it and all that is left in its group. Before it is waited for: its number is its own until then.
    fn kill_group(&self);
}

impl LeadsGroup for Child {
    fn kill_group(&self) {
        Pid::from_child(self).kill_group();
    }
}

impl LeadsGroup for Pid {
    fn kill_group(&self) {
        kill_process_group(*self, Signal::KILL).ok();
    }
}
