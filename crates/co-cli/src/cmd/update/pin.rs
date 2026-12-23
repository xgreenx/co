//! The commit of co's own repository a company runs: the `co-cli` line of the main checkout's [`PIN`], and GitHub's
//! word that this commit is on that repository's main and that its files passed the checks.

use std::cmp::Reverse;
use std::fmt;

use co_core::company::PROGRAM_REPOSITORY;
use co_core::{Repo, Sha};
use co_github::{ActionsRun, Conclusion, GitHub, GitHubError, JobAttempt, RunEvent};
use serde::Deserialize;

/// The folder whose crate names the commit, with the toolchain that builds it.
pub(super) const FOLDER: &str = "build/co";
/// The manifest that names it.
pub(super) const PIN: &str = "build/co/Cargo.toml";
/// The branch the commit is on.
const MAIN: &str = "main";
/// The checks a commit passes before it is built.
const LINUX: Checks = Checks {
    path: ".github/workflows/ci.yml",
    gate: "ci",
    skipped: None,
};
/// The checks on macOS: a commit is built whatever they say, and the update says what that is.
const MACOS: Checks = Checks {
    path: ".github/workflows/macos.yml",
    gate: "macos",
    skipped: Some("no machine"),
};

/// Why a commit is not built.
#[derive(Debug, thiserror::Error)]
pub enum PinError {
    /// The manifest is no manifest, or has no `co-cli`.
    #[error("{PIN} names no co-cli: {0}")]
    Manifest(#[from] toml::de::Error),
    /// The line names neither a commit of a GitHub repository nor a folder.
    #[error(
        "{PIN}: co-cli has a git address `https://github.com/<owner>/<repo>` and a rev of 40 characters, or a path"
    )]
    Line,
    /// The line names a repository that is not the company's `program`.
    #[error("{PIN} names {0}, but the company's settings take co from {PROGRAM_REPOSITORY}")]
    Elsewhere(Repo),
    /// GitHub did not answer.
    #[error("GitHub did not say whether {pin} is on main with its checks passed: {error}")]
    Unread {
        /// The commit asked about.
        pin: Pin,
        /// GitHub's answer.
        error: Box<GitHubError>,
    },
    /// Its repository's main does not hold it.
    #[error("{0} is not on its repository's main")]
    OffMain(Pin),
    /// A job of a run of its own on main failed.
    #[error("{0} is red on main: the job \"{1}\" failed")]
    Red(Pin, String),
    /// Its checks have not passed.
    #[error("{0} has no run of {checks} on main that ended in success, the newest: {1}", checks = LINUX.path)]
    Unchecked(Pin, String),
}

/// A workflow whose run checks a commit.
struct Checks {
    /// Its file.
    path: &'static str,
    /// Its job that passes when the tests did.
    gate: &'static str,
    /// Why the gate is skipped, where that has one reason: the run's own conclusion does not tell it.
    skipped: Option<&'static str>,
}

/// A commit of the repository that holds co's code.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pin {
    /// The repository.
    repo: Repo,
    /// The commit.
    rev: Sha,
}

/// The manifest's part that names the commit.
#[derive(Deserialize)]
struct Manifest {
    dependencies: Dependencies,
}

#[derive(Deserialize)]
struct Dependencies {
    #[serde(rename = "co-cli")]
    co: Dependency,
}

#[derive(Deserialize)]
struct Dependency {
    git: Option<String>,
    rev: Option<String>,
    path: Option<String>,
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

impl Pin {
    /// The commit `manifest` names; none when its `co-cli` is a folder of the checkout.
    pub fn of(manifest: &str) -> Result<Option<Pin>, PinError> {
        let co = toml::from_str::<Manifest>(manifest)?.dependencies.co;
        let (git, rev) = match (co.git, co.rev, co.path) {
            (None, None, Some(_)) => return Ok(None),
            (Some(git), Some(rev), None) => (git, rev),
            _ => return Err(PinError::Line),
        };
        let repo = git
            .strip_prefix("https://github.com/")
            .and_then(|name| name.parse::<Repo>().ok());
        match (repo, rev.parse()) {
            (Some(repo), Ok(_)) if repo.as_str() != PROGRAM_REPOSITORY => Err(PinError::Elsewhere(repo)),
            (Some(repo), Ok(rev)) => Ok(Some(Pin { repo, rev })),
            _ => Err(PinError::Line),
        }
    }

    /// The commit's 40 characters.
    pub fn rev(&self) -> &str {
        self.rev.as_str()
    }

    /// Its repository's address.
    pub fn url(&self) -> String {
        format!("https://github.com/{}", self.repo)
    }

    /// Refused unless GitHub says that the commit is on its repository's main and that its checks on Linux passed.
    /// Answers what its checks on macOS say where they have not passed.
    pub fn prove(&self, github: &dyn GitHub) -> Result<Option<String>, PinError> {
        let unread = |error| PinError::Unread {
            pin: self.clone(),
            error: Box::new(error),
        };
        if !github.contains(&self.repo, &self.rev, MAIN).map_err(unread)? {
            return Err(PinError::OffMain(self.clone()));
        }
        let runs = github.head_runs(&self.repo, &self.rev).map_err(unread)?;
        match self.outcome(&LINUX, &runs, github).map_err(unread)? {
            Outcome::Passed => {}
            Outcome::Red(job) => return Err(PinError::Red(self.clone(), job)),
            Outcome::Open(newest) => return Err(PinError::Unchecked(self.clone(), newest)),
        }
        Ok(match self.outcome(&MACOS, &runs, github) {
            Ok(Outcome::Passed) => None,
            Ok(Outcome::Red(job)) => Some(format!("{self} is red on macOS: the job \"{job}\" failed")),
            Ok(Outcome::Open(newest)) => Some(format!("{self} has not passed on macOS, the newest run: {newest}")),
            Err(e) => Some(format!("GitHub did not say whether {self} passed on macOS: {e}")),
        })
    }

    /// What `checks` say of this commit's files, from the newest of their `runs` on main back: the first that passed or
    /// has a red job tells.
    fn outcome(&self, checks: &Checks, runs: &[ActionsRun], github: &dyn GitHub) -> Result<Outcome, GitHubError> {
        let mut newest = None;
        for run in checks.among(runs, self) {
            let attempts = github.job_attempts(&self.repo, run.id)?;
            if let Some(job) = checks.red(&attempts) {
                return Ok(Outcome::Red(job.to_owned()));
            }
            if checks.gate_ended(run, &attempts, &Conclusion::Success) {
                return Ok(Outcome::Passed);
            }
            let skipped = run.completed() && checks.gate_ended(run, &attempts, &Conclusion::Skipped);
            newest.get_or_insert_with(|| match checks.skipped {
                Some(why) if skipped => why.to_owned(),
                _ => run.state(),
            });
        }
        Ok(Outcome::Open(newest.unwrap_or_else(|| "none".to_owned())))
    }
}

impl Checks {
    /// Their runs among `runs` at `pin` on main, from its repository and no fork, newest first.
    fn among<'a>(&self, runs: &'a [ActionsRun], pin: &Pin) -> Vec<&'a ActionsRun> {
        let mut found: Vec<_> = runs
            .iter()
            .filter(|run| run.path == self.path && run.head_repo == pin.repo.as_str() && run.head_sha == pin.rev)
            .filter(|run| run.head_branch == MAIN && run.event != RunEvent::PullRequest)
            .collect();
        found.sort_by_key(|run| Reverse(run.id));
        found
    }

    /// Whether the gate ended as `how` in the newest attempt of `run`. The run's own conclusion does not tell: GitHub
    /// ends it as cancelled where one job got no machine, though another try at that job passed.
    fn gate_ended(&self, run: &ActionsRun, attempts: &[JobAttempt], how: &Conclusion) -> bool {
        attempts
            .iter()
            .any(|job| job.name == self.gate && job.attempt == run.attempt && job.conclusion.as_ref() == Some(how))
    }

    /// A job that failed: one whose last ended attempt on a machine neither passed nor was skipped. A later attempt
    /// that got no machine says nothing about the files.
    fn red<'a>(&self, attempts: &'a [JobAttempt]) -> Option<&'a str> {
        let ended = || {
            let ran = attempts.iter().filter(|job| job.machine && job.name != self.gate);
            ran.filter_map(|job| Some((job, job.conclusion.as_ref()?)))
        };
        ended()
            .filter(|(_, how)| !matches!(how, Conclusion::Success | Conclusion::Skipped))
            .find(|(job, _)| !ended().any(|(later, _)| later.name == job.name && later.attempt > job.attempt))
            .map(|(job, _)| job.name.as_str())
    }
}

impl fmt::Display for Pin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}@{}", self.repo, self.rev)
    }
}
