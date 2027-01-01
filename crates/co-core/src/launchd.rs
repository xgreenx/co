//! A job launchd runs in the user's GUI domain, and the process it runs for it now.

use std::{
    sync::LazyLock,
    time::Duration,
};

use nix::unistd::Uid;
use regex::Regex;

use crate::{
    pattern,
    process::{
        Command,
        CommandRunner,
        Done,
        Pid,
        RunError,
    },
};

/// The program that asks launchd about a job.
const LAUNCHCTL: &str = "/bin/launchctl";

/// How long `launchctl print` may take.
const PRINT: Duration = Duration::from_secs(30);

/// How long launchd may take to load or unload a job, whose process has its own time to end.
const LOAD: Duration = Duration::from_secs(60);

/// The job's process as `launchctl print` names it: the first `pid = ` line.
static PID_LINE: LazyLock<Regex> = pattern!(r"(?m)^\s*pid = ([0-9]+)$");

/// What `launchctl print` says of a loaded job that decides how it starts again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Loaded {
    /// launchd pinned a code requirement for the job's program that the binary now at its path no longer meets
    /// (`needs LWCR update` among its properties).
    pub stale: bool,
    /// The plist launchd loaded the job from.
    pub plist: Option<String>,
    /// The process it runs now.
    pub pid: Option<Pid>,
}

impl Loaded {
    /// The print's text read for the job's own properties, path and process, its first of each.
    pub fn of(print: &str) -> Loaded {
        let field = |name: &str| {
            print
                .lines()
                .find_map(|line| line.trim().strip_prefix(name)?.strip_prefix(" = "))
        };
        Loaded {
            stale: field("properties").is_some_and(|properties| {
                properties
                    .split(" | ")
                    .any(|property| property == "needs LWCR update")
            }),
            plist: field("path").map(str::to_owned),
            pid: LaunchdJob::running(print),
        }
    }

    /// Whether launchd refuses to start it: it runs no process, and its program is another than launchd pinned.
    pub fn is_refused(&self) -> bool {
        self.stale && self.pid.is_none()
    }
}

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

    /// What launchd says of the job; none where it has no such job loaded.
    pub fn loaded(&self, runner: &dyn CommandRunner) -> Result<Option<Loaded>, RunError> {
        let done = self.print(runner)?;
        let print = done.succeeded().then_some(&done.stdout);
        Ok(print.map(|print| Loaded::of(&String::from_utf8_lossy(print))))
    }

    /// Ends the job's process, where it runs one, and starts it anew.
    pub fn restart(&self, runner: &dyn CommandRunner) -> Result<(), RunError> {
        let argv = [LAUNCHCTL, "kickstart", "-k", &self.target()].map(str::to_owned);
        runner.run(&Command::new(argv, LOAD))?.checked().map(drop)
    }

    /// Unloads the job, and ends its process.
    pub fn unload(&self, runner: &dyn CommandRunner) -> Result<(), RunError> {
        let argv = [LAUNCHCTL, "bootout", &self.target()].map(str::to_owned);
        runner.run(&Command::new(argv, LOAD))?.checked().map(drop)
    }

    /// Loads the job that `plist` describes. launchd refuses it to a program inside a sandbox.
    pub fn load(runner: &dyn CommandRunner, plist: &str) -> Result<(), RunError> {
        let argv =
            [LAUNCHCTL, "bootstrap", &LaunchdJob::domain(), plist].map(str::to_owned);
        runner.run(&Command::new(argv, LOAD))?.checked().map(drop)
    }

    /// This user's GUI domain, where launchd loads the job.
    fn domain() -> String {
        format!("gui/{}", Uid::current())
    }

    /// The job in this user's GUI domain, as `launchctl` names it.
    pub fn target(&self) -> String {
        format!("{}/{}", LaunchdJob::domain(), self.label)
    }

    /// What `launchctl print` answers for the job.
    fn print(&self, runner: &dyn CommandRunner) -> Result<Done, RunError> {
        let argv = [LAUNCHCTL, "print", &self.target()].map(str::to_owned);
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
