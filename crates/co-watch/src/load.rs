//! How busy this machine is, and which programs make it so.

use std::fmt::{self, Display, Formatter};
use std::sync::Arc;
use std::time::Duration;

use co_core::{Callers, Command, CommandRunner, Env, Pid, Refusal, RunError};
use co_messages::members::Staff;
use co_run::{Runs, RunsError, State};
use co_store::roster::Directory;
use sysinfo::System;
use thiserror::Error;

/// How long `ps` has to answer, on a machine that is busy.
const DEADLINE: Duration = Duration::from_secs(30);

/// A program that runs, by how much it uses.
#[derive(Clone, Debug, PartialEq)]
pub struct Program {
    /// Its file's name, without its arguments: they may hold a secret.
    pub name: String,
    /// The percent of one core it uses.
    pub percent: f64,
    /// The member it runs for; none for a program of nobody's.
    pub member: Option<String>,
}

/// A line of a list: `- rustc 98 %, ada`.
impl Display for Program {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        write!(f, "- {} {:.0} %", self.name, self.percent)?;
        match &self.member {
            Some(member) => write!(f, ", {member}"),
            None => f.write_str(", no member's"),
        }
    }
}

/// Why the programs are not known.
#[derive(Debug, Error)]
pub enum LoadError {
    /// `ps` did not list them.
    #[error(transparent)]
    Ps(#[from] RunError),
    /// The queue's runs do not read.
    #[error(transparent)]
    Runs(#[from] RunsError),
    /// The members do not read.
    #[error("the members do not read: {0}")]
    Staff(Refusal),
}

/// Where a duty reads how busy the machine is.
pub trait Load: Send + 'static {
    /// The load of the last minute: how many processes ran or waited for a core, on average.
    fn load(&self) -> f64;

    /// The `most` programs that use the most, the first one first.
    fn busiest(&self, most: usize) -> Result<Vec<Program>, LoadError>;
}

/// This machine, as the system tells of it.
pub struct ThisMachine<R> {
    /// What runs `ps`.
    pub runner: R,
    /// The queue's runs, whose processes no session stands above.
    pub runs: Runs,
    /// What names the session above a process.
    pub callers: Callers,
    /// The members.
    pub staff: Arc<dyn Staff>,
}

impl<R: CommandRunner + Send + 'static> Load for ThisMachine<R> {
    fn load(&self) -> f64 {
        System::load_average().one
    }

    fn busiest(&self, most: usize) -> Result<Vec<Program>, LoadError> {
        let argv = ["/bin/ps", "-Ao", "pid=,pcpu=,comm="].map(String::from);
        // A system that writes its numbers with a comma writes them with a point for this.
        let plain = Env([("LC_ALL".into(), "C".into())].into());
        let listed = self.runner.run(&Command::new(argv, DEADLINE).env(plain))?.checked()?;
        let listed = String::from_utf8_lossy(&listed.stdout);
        let mut using: Vec<Using<'_>> = listed.lines().filter_map(Using::of).collect();
        using.sort_by(|one, other| other.percent.total_cmp(&one.percent));
        using.truncate(most);

        let mut runs = self.runs.all()?;
        runs.retain(|run| matches!(run.state, State::AtLock | State::Running));
        let directory = self.staff.reach().map_err(LoadError::Staff)?.directory;
        let member = |pid: Pid| {
            let above = pid.ancestors();
            let run = runs.iter().find(|run| {
                let leads = run.entry.process.as_ref();
                leads.is_some_and(|leads| above.iter().any(|proc| proc.start() == *leads))
            });
            let owner = match run {
                Some(run) => run.entry.what.owner.clone(),
                None => self.callers.session(&above)?.0,
            };
            Some(Self::called(&directory, &owner).to_owned())
        };
        let programs = using.into_iter().map(|using| Program {
            name: using.name.to_owned(),
            percent: using.percent,
            member: member(using.pid),
        });
        Ok(programs.collect())
    }
}

impl<R> ThisMachine<R> {
    /// The name of whom `owner` is: a member's session, one that joined as a member, or a name already.
    fn called<'d>(directory: &'d Directory, owner: &'d str) -> &'d str {
        directory.label(directory.aliases.get(owner).map_or(owner, String::as_str))
    }
}

/// A line of `ps`.
struct Using<'l> {
    pid: Pid,
    percent: f64,
    name: &'l str,
}

impl<'l> Using<'l> {
    /// Reads the pid, the percent and the program's path, which may hold spaces; none for a line without them.
    fn of(line: &'l str) -> Option<Using<'l>> {
        let (pid, rest) = line.trim_start().split_once(' ')?;
        let (percent, path) = rest.trim_start().split_once(' ')?;
        let path = path.trim();
        Some(Using {
            pid: Pid(pid.parse().ok()?),
            percent: percent.parse().ok()?,
            name: path.rsplit('/').next().unwrap_or(path),
        })
    }
}
