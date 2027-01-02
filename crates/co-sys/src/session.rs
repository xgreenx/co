//! A child process in a session of its own, and the end of all that it started there.

use std::{
    collections::BTreeSet,
    io,
    os::unix::process::CommandExt,
    process::{
        Child,
        Command,
    },
    thread,
    time::{
        Duration,
        Instant,
    },
};

use rustix::process::{
    Pid,
    Signal,
    kill_process,
    kill_process_group,
};

use crate::Process;

/// How long to wait before looking again whether the killed ones went.
const AGAIN: Duration = Duration::from_millis(20);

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

/// A session, by the process that leads it. What a process starts stays in its session, also in a group of its own and
/// once its parent is gone, until it opens another.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Session(Process);

impl Session {
    /// That of a child of [`NewSession`]. Before the child is waited for: its number is its own until then.
    pub fn of(leader: &Child) -> Session {
        Session(Process(leader.id().cast_signed()))
    }

    /// Those that the living children of `parent` lead.
    pub fn below(parent: Process) -> io::Result<Vec<Session>> {
        let children = Process::of_user()?.into_iter();
        Ok(children
            .filter(|child| child.parent() == Some(parent) && child.leads_session())
            .map(Session)
            .collect())
    }

    /// Kills all that runs in it, with what a program of it started in another session and did not outlive, and waits `within`
    /// that time until they are gone.
    #[expect(
        clippy::disallowed_methods,
        reason = "the system announces the end of its own children alone"
    )]
    pub fn end(self, within: Duration) -> io::Result<()> {
        let until = Instant::now() + within;
        loop {
            let left = self.kill()?;
            if left == 0 {
                return Ok(());
            }
            if Instant::now() >= until {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    format!("{left} processes of its session still run"),
                ));
            }
            thread::sleep(AGAIN);
        }
    }

    /// Kills them, and answers how many those were. Each is stopped before any is killed: one that runs on could start
    /// another meanwhile, and a parent that is gone no longer leads to its child.
    fn kill(self) -> io::Result<usize> {
        let mut sessions = BTreeSet::from([self.0.0]);
        let mut stopped = BTreeSet::new();
        let listed = loop {
            let mut found = match Process::of_user() {
                Ok(all) => all,
                Err(error) => break Err(error),
            };
            found.retain(|process| {
                let is_of_it =
                    process.session().is_some_and(|of| sessions.contains(&of.0))
                        || process.parent().is_some_and(|of| stopped.contains(&of.0));
                is_of_it && !stopped.contains(&process.0) && process.runs()
            });
            if found.is_empty() {
                break Ok(());
            }
            for process in found {
                process.send(Signal::STOP);
                stopped.insert(process.0);
                if process.leads_session() {
                    sessions.insert(process.0);
                }
            }
        };
        for pid in &stopped {
            Process(*pid).send(Signal::KILL);
        }
        listed.map(|()| stopped.len())
    }
}

impl Process {
    /// The process that leads its session. None where no process runs at this pid, or where its session began outside of the
    /// container that this process runs in: Linux answers 0 then, which rustix takes for impossible.
    fn session(self) -> Option<Process> {
        // SAFETY: getsid takes a pid by value and reads no memory of this process.
        let leader = unsafe { libc::getsid(self.0) };
        (leader > 0).then_some(Process(leader))
    }

    fn leads_session(self) -> bool {
        self.session() == Some(self)
    }

    /// Whether it did not exit yet.
    fn runs(self) -> bool {
        self.entry().is_some_and(|entry| !entry.exited)
    }

    /// Sends it `signal`; one that is gone needs none.
    fn send(self, signal: Signal) {
        if let Some(pid) = Pid::from_raw(self.0) {
            kill_process(pid, signal).ok();
        }
    }
}
