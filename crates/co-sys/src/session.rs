//! A child process in a session of its own, and the end of all that it started there.

use std::{
    io,
    os::unix::process::CommandExt,
    process::{
        Child,
        Command,
    },
};

use rustix::process::{
    Pid,
    Signal,
    kill_process_group,
};

/// A command whose child leads a new session, with no controlling terminal.
pub trait NewSession {
    /// The command, set to start its child in a session of its own.
    fn new_session(&mut self) -> &mut Self;
}

impl NewSession for Command {
    fn new_session(&mut self) -> &mut Self {
        let setsid = || {
            // SAFETY: setsid takes no argument and touches no memory of the process; POSIX lists it as safe to call
            // between fork and exec.
            if unsafe { libc::setsid() } == -1 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        };
        // SAFETY: the hook runs in the forked child before exec, and calls only setsid and reads errno: it allocates
        // nothing and takes no lock another thread of the parent could have held at the fork.
        unsafe { self.pre_exec(setsid) }
    }
}

/// A child that leads a process group, such as one of [`NewSession`].
pub trait LeadsGroup {
    /// Kills the child and all that is left in its group. Before the child is waited for: its number is its own until then.
    fn kill_group(&self) -> io::Result<()>;
}

impl LeadsGroup for Child {
    fn kill_group(&self) -> io::Result<()> {
        Ok(kill_process_group(Pid::from_child(self), Signal::KILL)?)
    }
}
