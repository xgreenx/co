//! A job launchd runs in the user's GUI domain, and the process it runs for it now.

use std::sync::LazyLock;
use std::time::Duration;

use nix::unistd::Uid;
use regex::Regex;

use crate::process::{Command, CommandRunner, Done, Pid, RunError};

/// The program that asks launchd about a job.
const LAUNCHCTL: &str = "/bin/launchctl";

/// How long `launchctl print` may take.
const PRINT: Duration = Duration::from_secs(30);

/// The job's process as `launchctl print` names it: the first `pid = ` line.
static PID_LINE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?m)^\s*pid = ([0-9]+)$").expect("the pid pattern compiles"));

/// A launchd job of this user's GUI domain, by its label.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LaunchdJob<'a> {
    /// The job's label, such as `com.acme.msg-watch`.
    pub label: &'a str,
}

impl LaunchdJob<'_> {
    /// The process launchd runs for the job now, as launchd itself reports it; none when the job runs none or
    /// launchd knows no such job.
    pub fn pid(&self, runner: &dyn CommandRunner) -> Result<Option<Pid>, RunError> {
        let done = self.print(runner)?;
        if !done.succeeded() {
            return Ok(None);
        }
        Ok(LaunchdJob::running(&String::from_utf8_lossy(&done.stdout)))
    }

    /// Whether launchd holds the job: `launchctl print` answers for a loaded job, whether or not it runs a process
    /// now, and fails for one never loaded or booted out.
    pub fn loaded(&self, runner: &dyn CommandRunner) -> Result<bool, RunError> {
        Ok(self.print(runner)?.succeeded())
    }

    /// What `launchctl print` answers for the job.
    fn print(&self, runner: &dyn CommandRunner) -> Result<Done, RunError> {
        let target = format!("gui/{}/{}", Uid::current(), self.label);
        let argv = [LAUNCHCTL, "print", &target].map(str::to_owned);
        runner.run(&Command::new(argv, PRINT))
    }

    /// The pid in a job's `launchctl print`, which names one only while the job runs.
    fn running(print: &str) -> Option<Pid> {
        PID_LINE
            .captures(print)
            .and_then(|found| found[1].parse().ok())
            .map(Pid)
    }
}
