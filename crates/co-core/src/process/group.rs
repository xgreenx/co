//! The end of a process group.

use std::{
    process::Child,
    thread,
    time::{
        Duration,
        Instant,
    },
};

use rustix::process::{
    Pid,
    Signal,
    kill_process_group,
};

/// How long to wait before a group is killed again.
const AGAIN: Duration = Duration::from_millis(1);
/// How long a killed group may take to end. One that the system holds longer is left to it.
const LONGEST: Duration = Duration::from_secs(2);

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
    /// macOS misses a child that is being forked at the kill, so the group is killed there until the system finds nobody alive in
    /// it. Linux lets no fork end that a signal came into, and counts a dead leader that nobody waited for.
    #[expect(
        clippy::disallowed_methods,
        reason = "the system announces the end of a process, not that of a group"
    )]
    fn kill_group(&self) {
        let until = Instant::now() + LONGEST;
        while kill_process_group(*self, Signal::KILL).is_ok() && cfg!(target_os = "macos")
        {
            if Instant::now() > until {
                tracing::warn!(
                    group = self.as_raw_nonzero(),
                    "co: a killed group still runs"
                );
                return;
            }
            thread::sleep(AGAIN);
        }
    }
}
