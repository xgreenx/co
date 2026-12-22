//! The plan usage a vendor CLI reports: its limits, read by running the CLI under the member's home, and the CLI
//! process a read asks over its standard streams.

use std::ffi::OsString;
use std::io::{self, BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

use co_core::PlanLimit;

use crate::{AdapterError, Vendor};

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
    fn read(&self, home: &Path, env: &[(&'static str, String)]) -> Result<UsageRead, AdapterError>;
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
        argv: &[OsString],
        home: &Path,
        env: &[(&'static str, String)],
    ) -> Result<Asked, AdapterError> {
        let failed = |why: String| AdapterError::Usage { vendor, why };
        let (program, args) = argv
            .split_first()
            .ok_or_else(|| failed("no command reads the usage".to_owned()))?;
        let mut child = Command::new(program)
            .args(args)
            .env("HOME", home)
            .envs(env.iter().map(|(name, value)| (*name, value)))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|error| failed(format!("{} did not start: {error}", program.to_string_lossy())))?;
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
        self.lines.recv_timeout(left).map_err(|ended| AdapterError::Usage {
            vendor: self.vendor,
            why: match ended {
                RecvTimeoutError::Timeout => format!("the CLI said nothing more within {USAGE_WITHIN:?}"),
                RecvTimeoutError::Disconnected => "the CLI's output ended before its answer".to_owned(),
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
            why: format!("the CLI took no request: {error}"),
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
