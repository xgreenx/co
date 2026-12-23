//! A wait for a child's end that has a limit.

use std::process::{Child, ExitStatus};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use rustix::process::{Pid, WaitId, WaitIdOptions, waitid};

/// Waits for a child's end, at most so long.
pub trait ExitsWithin {
    /// Its status once it ended by itself; none when it still runs after `limit`. Its input stays open meanwhile, where
    /// `Child::wait` closes it first.
    fn exits_within(&mut self, limit: Duration) -> Option<ExitStatus>;
}

impl ExitsWithin for Child {
    #[track_caller]
    fn exits_within(&mut self, limit: Duration) -> Option<ExitStatus> {
        let pid = Pid::from_child(self);
        let (send, exited) = mpsc::channel();
        thread::spawn(move || {
            // NOWAIT leaves the child for the `wait` below. A receiver gone at its limit wants no answer.
            let _ = send.send(waitid(WaitId::Pid(pid), WaitIdOptions::EXITED | WaitIdOptions::NOWAIT).is_ok());
        });
        exited.recv_timeout(limit).ok()?;
        Some(self.wait().expect("the child is the test's own"))
    }
}
