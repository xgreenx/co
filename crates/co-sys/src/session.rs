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
    pub fn end(self, within: Duration) -> io::Result<()> {
        Process::end_all(within, |stopped| {
            let mut all = Process::of_user()?;
            let leads = |process: Process| {
                process == self.0
                    || stopped.contains(&process.0) && process.leads_session()
            };
            all.retain(|process| {
                let is_of_it = process.session().is_some_and(leads)
                    || process.parent().is_some_and(|of| stopped.contains(&of.0));
                is_of_it && process.runs()
            });
            Ok(all)
        })
    }
}

impl Process {
    /// Kills all that `finds` answers, and waits `within` that time until it finds none. It is asked again with the pids of those
    /// stopped so far until it names no other. A list that does not read is asked for again.
    #[expect(
        clippy::disallowed_methods,
        reason = "the system announces the end of its own children alone"
    )]
    pub fn end_all(
        within: Duration,
        finds: impl Fn(&BTreeSet<i32>) -> io::Result<Vec<Process>>,
    ) -> io::Result<()> {
        let until = Instant::now() + within;
        loop {
            let left = match Process::kill_all(&finds) {
                Ok(0) => return Ok(()),
                Ok(killed) => io::Error::other(format!("{killed} still run")),
                Err(error) => error,
            };
            if Instant::now() >= until {
                return Err(left);
            }
            thread::sleep(AGAIN);
        }
    }

    /// Kills them, and answers how many those were. Each is stopped before any is killed: one that runs on could start another
    /// meanwhile, and a parent that is gone no longer leads to its child. Where a list does not read, what was stopped by then
    /// is killed all the same.
    fn kill_all(
        finds: impl Fn(&BTreeSet<i32>) -> io::Result<Vec<Process>>,
    ) -> io::Result<usize> {
        let mut stopped = BTreeSet::new();
        let listed = loop {
            let mut found = match finds(&stopped) {
                Ok(found) => found,
                Err(error) => break Err(error),
            };
            found.retain(|process| stopped.insert(process.0));
            if found.is_empty() {
                break Ok(());
            }
            for process in found {
                process.send(Signal::STOP);
            }
        };
        for pid in &stopped {
            Process(*pid).send(Signal::KILL);
        }
        listed.map(|()| stopped.len())
    }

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
