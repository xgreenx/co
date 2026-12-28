//! A commit of a repository on GitHub, and GitHub's word that it is on that repository's main and that its files passed
//! the checks.

use std::{
    cmp::Reverse,
    collections::BTreeMap,
    fmt,
};

use co_core::{
    At,
    Conclusion,
    Refuses,
    Repo,
    Sha,
};
use thiserror::Error;

use super::{
    GitHub,
    actions::{
        ActionsRun,
        JobAttempt,
        RunEvent,
    },
    error::GitHubError,
    gate::{
        Gate,
        NO_MACHINE,
        Tested,
    },
};

/// The branch the commit is on.
pub(crate) const MAIN: &str = "main";
/// The checks that prove a commit.
const CHECKS: Checks = Checks {
    path: ".github/workflows/ci.yml",
    gate: Gate("ci"),
};

/// Why a commit is not proven.
#[derive(Debug, Error)]
pub enum CommitError {
    /// GitHub did not answer.
    #[error(
        "GitHub did not say whether {commit} is on main with its checks passed: {error}"
    )]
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
    #[error("{0} has no run of {checks} on main that ended in success, the newest: {1}", checks = CHECKS.path)]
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
    /// The file of the workflow whose run checks a commit, as GitHub's events name it.
    pub const CHECKS: &'static str = "ci.yml";

    /// When the newest commits of `repo`'s main passed their checks. [`Commit::prove`] says it of one for sure.
    pub fn passed_on_main(
        repo: &Repo,
        github: &(impl GitHub + ?Sized),
    ) -> Result<BTreeMap<Sha, At>, GitHubError> {
        let runs = github.runs(repo, Commit::CHECKS, "push", Some(MAIN))?;
        Ok(runs
            .into_iter()
            .filter(|run| run.conclusion == Some(Conclusion::Success))
            .map(|run| (run.head, run.changed))
            .collect())
    }

    /// The jobs of the newest run of `workflow`, a file of its repository, for this commit on main, while that run goes on;
    /// none where none does.
    pub fn under_way(
        &self,
        workflow: &str,
        github: &(impl GitHub + ?Sized),
    ) -> Result<Vec<JobAttempt>, GitHubError> {
        let runs = github.head_runs(&self.repo, &self.rev)?;
        let of_it = runs.iter().filter(|run| {
            run.path == workflow
                && run.head_repo == self.repo.as_str()
                && run.head_branch == MAIN
        });
        match of_it.max_by_key(|run| run.id) {
            Some(run) if !run.completed() => github.job_attempts(&self.repo, run.id),
            _ => Ok(Vec::new()),
        }
    }

    /// Its repository's address.
    pub fn url(&self) -> String {
        format!("https://github.com/{}", self.repo)
    }

    /// Refused unless GitHub says that the commit is on its repository's main and that its checks passed.
    pub fn prove(&self, github: &(impl GitHub + ?Sized)) -> Result<(), CommitError> {
        let unread = |error| CommitError::Unread {
            commit: self.clone(),
            error: Box::new(error),
        };
        if !github
            .contains(&self.repo, &self.rev, MAIN)
            .map_err(unread)?
        {
            return Err(CommitError::OffMain(self.clone()));
        }
        let runs = github.head_runs(&self.repo, &self.rev).map_err(unread)?;
        match self.outcome(&runs, github).map_err(unread)? {
            Outcome::Passed => Ok(()),
            Outcome::Red(job) => Err(CommitError::Red(self.clone(), job)),
            Outcome::Open(newest) => Err(CommitError::Unchecked(self.clone(), newest)),
        }
    }

    /// What [`CHECKS`] say of this commit's files, from the newest of their `runs` on main back: the first that passed or
    /// has a red job tells.
    fn outcome(
        &self,
        runs: &[ActionsRun],
        github: &(impl GitHub + ?Sized),
    ) -> Result<Outcome, GitHubError> {
        let mut newest = None;
        for run in CHECKS.among(runs, self) {
            let attempts = github.job_attempts(&self.repo, run.id)?;
            let stands = match CHECKS.gate.tested(run.attempt, &attempts) {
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
            .filter(|run| {
                run.path == self.path
                    && run.head_repo == commit.repo.as_str()
                    && run.head_sha == commit.rev
            })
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
