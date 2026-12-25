//! A commit of a repository on GitHub, and GitHub's word that it is on that repository's main and that its files passed
//! the checks.

use std::cmp::Reverse;
use std::fmt;

use co_core::{Refuses, Repo, Sha};
use thiserror::Error;

use super::GitHub;
use super::actions::{ActionsRun, RunEvent};
use super::error::GitHubError;
use super::gate::{Gate, NO_MACHINE, Tested};

/// The branch the commit is on.
pub(crate) const MAIN: &str = "main";
/// The checks that prove a commit.
const LINUX: Checks = Checks {
    path: ".github/workflows/ci.yml",
    gate: Gate("ci"),
};
/// The checks on macOS, which prove nothing: [`Commit::on_macos`] tells what they say.
const MACOS: Checks = Checks {
    path: ".github/workflows/macos.yml",
    gate: Gate("macos"),
};

/// Why a commit is not proven.
#[derive(Debug, Error)]
pub enum CommitError {
    /// GitHub did not answer.
    #[error("GitHub did not say whether {commit} is on main with its checks passed: {error}")]
    Unread {
        /// The commit asked about.
        commit: Commit,
        /// GitHub's answer.
        error: Box<GitHubError>,
    },
    /// Its repository's main does not hold it.
    #[error("{0} is not on its repository's main")]
    OffMain(Commit),
    /// A job of a run of its own on main failed.
    #[error("{0} is red on main: the job \"{1}\" failed")]
    Red(Commit, String),
    /// Its checks have not passed.
    #[error("{0} has no run of {checks} on main that ended in success, the newest: {1}", checks = LINUX.path)]
    Unchecked(Commit, String),
}

impl Refuses for CommitError {}

/// A workflow whose run checks a commit.
struct Checks {
    /// Its file.
    path: &'static str,
    /// Its job that passes when the tests did.
    gate: Gate<'static>,
}

/// A commit of a repository on GitHub.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Commit {
    /// The repository.
    pub repo: Repo,
    /// The commit.
    pub rev: Sha,
}

/// What a workflow's runs say of the files they tested.
#[derive(Debug, PartialEq, Eq)]
enum Outcome {
    /// The [`Checks::gate`] passed in its newest attempt, and no job is red.
    Passed,
    /// This job failed.
    Red(String),
    /// Neither, and how the newest run stands: it waits, runs, or a job got no machine; `none` where there is no run.
    Open(String),
}

impl Commit {
    /// Its repository's address.
    pub fn url(&self) -> String {
        format!("https://github.com/{}", self.repo)
    }

    /// Refused unless GitHub says that the commit is on its repository's main and that its checks on Linux passed.
    /// Answers every run of its.
    pub fn prove(&self, github: &(impl GitHub + ?Sized)) -> Result<Vec<ActionsRun>, CommitError> {
        let unread = |error| CommitError::Unread {
            commit: self.clone(),
            error: Box::new(error),
        };
        if !github.contains(&self.repo, &self.rev, MAIN).map_err(unread)? {
            return Err(CommitError::OffMain(self.clone()));
        }
        let runs = github.head_runs(&self.repo, &self.rev).map_err(unread)?;
        match self.outcome(&LINUX, &runs, github).map_err(unread)? {
            Outcome::Passed => Ok(runs),
            Outcome::Red(job) => Err(CommitError::Red(self.clone(), job)),
            Outcome::Open(newest) => Err(CommitError::Unchecked(self.clone(), newest)),
        }
    }

    /// What its checks on macOS say among `runs`, the runs that [`Commit::prove`] answered; none where they passed.
    pub fn on_macos(&self, runs: &[ActionsRun], github: &(impl GitHub + ?Sized)) -> Option<String> {
        match self.outcome(&MACOS, runs, github) {
            Ok(Outcome::Passed) => None,
            Ok(Outcome::Red(job)) => Some(format!("{self} is red on macOS: the job \"{job}\" failed")),
            Ok(Outcome::Open(newest)) => Some(format!("{self} has not passed on macOS, the newest run: {newest}")),
            Err(e) => Some(format!("GitHub did not say whether {self} passed on macOS: {e}")),
        }
    }

    /// What `checks` say of this commit's files, from the newest of their `runs` on main back: the first that passed or
    /// has a red job tells.
    fn outcome(
        &self,
        checks: &Checks,
        runs: &[ActionsRun],
        github: &(impl GitHub + ?Sized),
    ) -> Result<Outcome, GitHubError> {
        let mut newest = None;
        for run in checks.among(runs, self) {
            let attempts = github.job_attempts(&self.repo, run.id)?;
            let stands = match checks.gate.tested(run.attempt, &attempts) {
                Tested::Red(job) => return Ok(Outcome::Red(job)),
                Tested::Passed => return Ok(Outcome::Passed),
                Tested::NoMachine if run.completed() => NO_MACHINE.to_owned(),
                Tested::NoMachine | Tested::Open => run.state(),
            };
            newest.get_or_insert(stands);
        }
        Ok(Outcome::Open(newest.unwrap_or_else(|| "none".to_owned())))
    }
}

impl Checks {
    /// Their runs among `runs` at `commit` on main, from its repository and no fork, newest first.
    fn among<'a>(&self, runs: &'a [ActionsRun], commit: &Commit) -> Vec<&'a ActionsRun> {
        let mut found: Vec<_> = runs
            .iter()
            .filter(|run| run.path == self.path && run.head_repo == commit.repo.as_str() && run.head_sha == commit.rev)
            .filter(|run| run.head_branch == MAIN && run.event != RunEvent::PullRequest)
            .collect();
        found.sort_by_key(|run| Reverse(run.id));
        found
    }
}

impl fmt::Display for Commit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}@{}", self.repo, self.rev)
    }
}
