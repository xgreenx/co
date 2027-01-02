//! The timeout shim: a command run for a limited time, with GNU timeout's arguments and exit codes. macOS ships none.

use std::{
    io::{
        self,
        ErrorKind,
    },
    os::unix::process::{
        CommandExt as _,
        ExitStatusExt as _,
    },
    process::{
        Command,
        ExitStatus,
    },
    str::FromStr,
    sync::mpsc::{
        self,
        RecvTimeoutError,
    },
    thread,
    time::Instant,
};

use co_core::{
    LeadsGroup as _,
    StartsAlone as _,
};
use nix::{
    errno::Errno,
    sys::signal::{
        Signal,
        killpg,
    },
    unistd::Pid,
};
use signal_hook::{
    consts::{
        SIGCHLD,
        SIGHUP,
        SIGINT,
        SIGQUIT,
        SIGTERM,
    },
    iterator::Signals,
};
use thiserror::Error;

use super::Limit;

/// The exit code of a command stopped at its limit.
const TIMED_OUT: u8 = 124;

/// What a signal's number is added to for the exit code of a command it ended.
const SIGNALLED: i32 = 128;

/// The signal a command gets at its limit, read from a name with or without SIG, or from a number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StopSignal(pub Signal);

impl FromStr for StopSignal {
    type Err = Errno;

    fn from_str(text: &str) -> Result<StopSignal, Errno> {
        match text.parse::<i32>() {
            Ok(number) => Signal::try_from(number),
            Err(_) if text.starts_with("SIG") => text.parse(),
            Err(_) => format!("SIG{text}").parse(),
        }
        .map(StopSignal)
    }
}

/// Why a command did not run under its limit.
#[derive(Debug, Error)]
pub enum TimeoutError {
    /// The command did not start.
    #[error("{command} did not start: {source}")]
    Start {
        /// The program.
        command: String,
        /// Why.
        source: io::Error,
    },
    /// The shim could not follow it.
    #[error(transparent)]
    Io(#[from] io::Error),
}

impl TimeoutError {
    /// GNU timeout's exit code for it: 127 for a command that is not there, 126 for one that cannot run, else 125.
    pub fn code(&self) -> u8 {
        match self {
            TimeoutError::Start { source, .. }
                if source.kind() == ErrorKind::NotFound =>
            {
                127
            }
            TimeoutError::Start { .. } => 126,
            TimeoutError::Io(_) => 125,
        }
    }
}

/// How a command is stopped once it ran too long.
#[derive(Clone, Copy, Debug)]
pub struct Timeout {
    /// How long it may run.
    pub limit: Limit,
    /// What it and every process of its group get then.
    pub signal: StopSignal,
    /// How long after that they are killed, when the command still runs.
    pub kill_after: Option<Limit>,
}

impl Timeout {
    /// Runs `command` in a process group of its own and answers its exit code: its own, 124 when it was stopped at the
    /// limit, or 128 and the number of the signal that ended it, SIGKILL at the limit included. A SIGTERM, SIGINT,
    /// SIGHUP or SIGQUIT that reaches the shim goes on to the group, which no other process stops.
    pub fn run(&self, command: &mut Command) -> Result<u8, TimeoutError> {
        // Listening before the command starts, so its end is heard however soon it comes.
        let mut signals = Signals::new([SIGCHLD, SIGHUP, SIGINT, SIGQUIT, SIGTERM])?;
        let mut child = command.process_group(0).start_alone().map_err(|source| {
            TimeoutError::Start {
                command: command.get_program().display().to_string(),
                source,
            }
        })?;
        let group = Group(Pid::from_raw(
            i32::try_from(child.id()).map_err(io::Error::other)?,
        ));
        let (tell, told) = mpsc::channel();
        thread::spawn(move || signals.forever().try_for_each(|signal| tell.send(signal)));

        let kill = StopSignal(Signal::SIGKILL);
        let mut stops =
            [(Some(self.limit), self.signal), (self.kill_after, kill)].into_iter();
        let mut next = stops.next();
        let mut ends = self.limit.ends();
        let mut timed_out = false;
        loop {
            // Only this reaps the child, so until it does the group's id is no other group's.
            if let Some(status) = child.try_wait()? {
                return Ok(status.answer(timed_out));
            }
            if let (Some(at), Some((_, signal))) = (ends, next)
                && at <= Instant::now()
            {
                match signal.0 {
                    Signal::SIGKILL => child.kill_group(),
                    signal => group.stop(signal),
                }
                timed_out = true;
                next = stops.next();
                ends = next.and_then(|(limit, _)| limit).and_then(Limit::ends);
                continue;
            }
            let heard = match ends {
                Some(at) => {
                    told.recv_timeout(at.saturating_duration_since(Instant::now()))
                }
                None => told.recv().map_err(|_| RecvTimeoutError::Disconnected),
            };
            match heard {
                Ok(SIGCHLD) | Err(RecvTimeoutError::Timeout) => {}
                Ok(signal) => {
                    group.stop(Signal::try_from(signal).map_err(io::Error::from)?)
                }
                Err(RecvTimeoutError::Disconnected) => {
                    return Err(
                        io::Error::other("the shim no longer hears its signals").into()
                    );
                }
            }
        }
    }
}

/// The process group a command leads.
#[derive(Clone, Copy, Debug)]
struct Group(Pid);

impl Group {
    /// Sends the group `signal`, and SIGCONT after it, as a stopped process takes no other signal until it goes on.
    fn stop(self, signal: Signal) {
        for signal in [signal, Signal::SIGCONT] {
            match killpg(self.0, signal) {
                // The group ended, or on macOS only its unreaped leader is left.
                Ok(()) | Err(Errno::ESRCH | Errno::EPERM) => {}
                Err(error) => {
                    tracing::warn!(%error, %signal, "co_command::shim::timeout: the group got no signal")
                }
            }
        }
    }
}

/// How a command that ended is answered.
trait Answer {
    /// The exit code for this status, `timed_out` when the command was stopped at its limit.
    fn answer(self, timed_out: bool) -> u8;
}

impl Answer for ExitStatus {
    fn answer(self, timed_out: bool) -> u8 {
        let code = match self.signal() {
            Some(signal) if !timed_out || signal == Signal::SIGKILL as i32 => {
                SIGNALLED + signal
            }
            _ if timed_out => return TIMED_OUT,
            _ => self.code().unwrap_or_default(),
        };
        u8::try_from(code).unwrap_or(u8::MAX)
    }
}
