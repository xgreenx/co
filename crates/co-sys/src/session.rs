//! A child process in a session of its own.

use std::io;
use std::os::unix::process::CommandExt;
use std::process::Command;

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
