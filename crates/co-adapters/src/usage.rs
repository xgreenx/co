//! The plan usage a vendor CLI reports: its limits, read by running the CLI under the member's home, and the CLI
//! process a read asks over its standard streams.

use std::{
    ffi::{
        OsStr,
        OsString,
    },
    io::{
        self,
        BufRead,
        BufReader,
        Write,
    },
    path::Path,
    process::{
        Child,
        ChildStdin,
        Command,
        Stdio,
    },
    sync::mpsc::{
        self,
        Receiver,
        RecvTimeoutError,
    },
    thread,
    time::{
        Duration,
        Instant,
    },
};

use co_core::{
    PlanLimit,
    StartsAlone as _,
};
use thiserror::Error;

use crate::{
    AdapterError,
    Vendor,
};

/// How long one usage read may take, the CLI's start included.
pub const USAGE_WITHIN: Duration = Duration::from_secs(30);

/// What one usage read found: the plan's limits, and the CLI's answer they were read from, which the launcher logs
/// once so a change of the vendor's shape shows. The answer holds the usage alone: no token, header or sign-in.
#[derive(Clone, Debug, PartialEq)]
pub struct UsageRead {
    /// The plan's limits, in the order the CLI lists them.
    pub limits: Vec<PlanLimit>,
    /// The CLI's answer.
    pub answer: String,
}

/// A vendor's way of reading its plan's usage, which the launcher runs on a thread of its own after a turn.
pub trait ReadUsage: Send {
    /// The plan's limits, from the CLI run with `home` as its `HOME` and `env` beside it.
    fn read(
        &self,
        home: &Path,
        env: &[(&'static str, String)],
    ) -> Result<UsageRead, AdapterError>;
}

/// Why a usage read found no limits.
#[derive(Debug, Error)]
pub enum NoUsage {
    /// The CLI did not start.
    #[error("{program} did not start: {source}")]
    NotStarted {
        /// The CLI.
        program: String,
        /// Why.
        source: io::Error,
    },
    /// The CLI printed nothing more before the read's deadline.
    #[error("the CLI said nothing more within {USAGE_WITHIN:?}")]
    Silent,
    /// The CLI's output ended first.
    #[error("the CLI's output ended before its answer")]
    Ended,
    /// The CLI's stdin took nothing.
    #[error("the CLI took no request: {0}")]
    NotAsked(#[source] io::Error),
    /// The answer is another shape.
    #[error("the answer does not read: {0}")]
    Unread(#[from] serde_json::Error),
    /// The vendor's own words for why it tells none.
    #[error("no usage was answered: {0}")]
    Refused(String),
    /// The answer lacks what holds the limits.
    #[error("the answer names no {0}")]
    Unnamed(&'static str),
    /// No port is free for the CLI's server.
    #[error("no loopback port is free: {0}")]
    NoPort(#[source] io::Error),
    /// The server's first line names no token.
    #[error("the server's first line names no bearer token: {0}")]
    NoToken(#[source] serde_json::Error),
    /// The server listens beyond this machine, where no token goes.
    #[error("the server serves {0:?}, not this machine's loopback")]
    Elsewhere(String),
    /// The server did not take the request, or its answer broke off.
    #[error("the server gave no answer: {0}")]
    Unreached(#[from] io::Error),
    /// The server's answer is no HTTP.
    #[error("the server's answer is no HTTP: {0}")]
    NoHttp(#[from] httparse::Error),
    /// The server's answer ended inside its head.
    #[error("the server's answer ended inside its head")]
    CutShort,
    /// The server refused.
    #[error("the server answered {0:?}")]
    Code(Option<u16>),
}

/// A CLI process a usage read asks over its stdin and stdout, ended when dropped.
pub(crate) struct Asked {
    vendor: Vendor,
    child: Child,
    input: Option<ChildStdin>,
    lines: Receiver<String>,
    deadline: Instant,
}

impl Asked {
    /// `argv` started with `home` as its `HOME` and `env` beside it, its stdout read line by line on a thread.
    pub(crate) fn start(
        vendor: Vendor,
        argv: (&OsStr, &[OsString]),
        home: &Path,
        env: &[(&'static str, String)],
    ) -> Result<Asked, AdapterError> {
        let failed = |why| AdapterError::Usage { vendor, why };
        let (program, args) = argv;
        let mut child = Command::new(program)
            .args(args)
            .env("HOME", home)
            .envs(env.iter().map(|(name, value)| (*name, value)))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .start_alone()
            .map_err(|source| {
                failed(NoUsage::NotStarted {
                    program: program.to_string_lossy().into_owned(),
                    source,
                })
            })?;
        let input = child.stdin.take();
        let output = child.stdout.take();
        let (sender, lines) = mpsc::channel();
        if let Some(output) = output {
            thread::spawn(move || {
                for line in BufReader::new(output).lines().map_while(Result::ok) {
                    if sender.send(line).is_err() {
                        break;
                    }
                }
            });
        }
        Ok(Asked {
            vendor,
            child,
            input,
            lines,
            deadline: Instant::now() + USAGE_WITHIN,
        })
    }

    /// The next line the CLI prints before the read's deadline; an error says whether the time or the output ended.
    pub(crate) fn line(&self) -> Result<String, AdapterError> {
        let left = self.deadline.saturating_duration_since(Instant::now());
        self.lines
            .recv_timeout(left)
            .map_err(|ended| AdapterError::Usage {
                vendor: self.vendor,
                why: match ended {
                    RecvTimeoutError::Timeout => NoUsage::Silent,
                    RecvTimeoutError::Disconnected => NoUsage::Ended,
                },
            })
    }

    /// Writes `line` and a line end to the CLI's stdin, which stays open.
    pub(crate) fn write(&mut self, line: &str) -> Result<(), AdapterError> {
        let written = match self.input.as_mut() {
            Some(input) => writeln!(input, "{line}").and_then(|()| input.flush()),
            None => Err(io::Error::other("its stdin is closed")),
        };
        written.map_err(|error| AdapterError::Usage {
            vendor: self.vendor,
            why: NoUsage::NotAsked(error),
        })
    }
}

impl Drop for Asked {
    fn drop(&mut self) {
        drop(self.input.take());
        if let Err(error) = self.child.kill() {
            tracing::debug!(%error, "co_adapters::usage::Asked::drop: the usage read's CLI had ended");
        }
        if let Err(error) = self.child.wait() {
            tracing::warn!(%error, "co_adapters::usage::Asked::drop: the usage read's CLI was not reaped");
        }
    }
}
