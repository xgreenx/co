//! The commit of co's own repository a company runs: the `co-cli` line of the main checkout's [`PIN`], and GitHub's
//! word that this commit is on that repository's main and that its files passed the checks. Beside it may stand the
//! release that holds the program GitHub built of it.

use std::cmp::Reverse;
use std::fmt;
use std::iter;

use co_core::company::PROGRAM_REPOSITORY;
use co_core::{Env, Refuses, Repo, Sha};
use co_github::{ActionsRun, Gate, GitHub, GitHubError, NO_MACHINE, RunEvent, Tested};
use serde::Deserialize;
use toml::de::Error as TomlError;

use super::fetch::{FetchError, Program, Release, Sum};

/// The folder whose crate names the commit, with the toolchain that builds it.
pub(crate) const FOLDER: &str = "build/co";
/// The manifest that names it.
pub(crate) const PIN: &str = "build/co/Cargo.toml";
/// The branch the commit is on.
const MAIN: &str = "main";
/// The checks a commit passes before it is built.
const LINUX: Checks = Checks {
    path: ".github/workflows/ci.yml",
    gate: Gate("ci"),
};
/// The checks on macOS: a commit is built whatever they say, and the update says what that is.
const MACOS: Checks = Checks {
    path: ".github/workflows/macos.yml",
    gate: Gate("macos"),
};

/// Why a commit is not built.
#[derive(Debug, thiserror::Error)]
pub(crate) enum PinError {
    /// The manifest is no manifest, has no `co-cli`, or names a release by half.
    #[error("{PIN} does not read: {0}")]
    Manifest(#[from] TomlError),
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
        pin: Source,
        /// GitHub's answer.
        error: Box<GitHubError>,
    },
    /// Its repository's main does not hold it.
    #[error("{0} is not on its repository's main")]
    OffMain(Source),
    /// A job of a run of its own on main failed.
    #[error("{0} is red on main: the job \"{1}\" failed")]
    Red(Source, String),
    /// Its checks have not passed.
    #[error("{0} has no run of {checks} on main that ended in success, the newest: {1}", checks = LINUX.path)]
    Unchecked(Source, String),
}

impl Refuses for PinError {}

/// A workflow whose run checks a commit.
struct Checks {
    /// Its file.
    path: &'static str,
    /// Its job that passes when the tests did.
    gate: Gate<'static>,
}

/// A commit of a repository on GitHub.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Source {
    /// The repository.
    pub(crate) repo: Repo,
    /// The commit.
    pub(crate) rev: Sha,
}

/// A commit of the repository that holds co's code.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Pin {
    /// The commit.
    source: Source,
    /// The release that holds its program; none where the manifest names none.
    release: Option<Box<Release>>,
}

/// The manifest's part that names the commit.
#[derive(Deserialize)]
struct Manifest {
    package: Option<Package>,
    dependencies: Dependencies,
}

#[derive(Deserialize)]
struct Package {
    #[serde(default)]
    metadata: Metadata,
}

#[derive(Default, Deserialize)]
struct Metadata {
    co: Option<Box<Release>>,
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
    pub(crate) fn of(manifest: &str) -> Result<Option<Pin>, PinError> {
        let Manifest { package, dependencies } = toml::from_str(manifest)?;
        let co = dependencies.co;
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
            (Some(repo), Ok(rev)) => Ok(Some(Pin {
                source: Source { repo, rev },
                release: package.and_then(|package| package.metadata.co),
            })),
            _ => Err(PinError::Line),
        }
    }

    /// The commit's 40 characters.
    pub(crate) fn rev(&self) -> &str {
        self.source.rev.as_str()
    }

    /// What names its program: the commit and, where the manifest holds one of its program for this platform, the
    /// checksum, each on its line.
    pub(crate) fn names(&self) -> String {
        let sum = self
            .release
            .as_ref()
            .and_then(|release| release.sum(&self.source.rev).ok());
        iter::once(self.source.rev.to_string())
            .chain(sum.map(Sum::to_string))
            .map(|name| name + "\n")
            .collect()
    }

    /// Its repository's address.
    pub(crate) fn url(&self) -> String {
        self.source.url()
    }

    /// The program GitHub built of it, asked for with `env`; none where the manifest names no release.
    pub(crate) fn fetch(&self, env: &Env) -> Option<Result<Program, FetchError>> {
        self.release
            .as_ref()
            .map(|release| release.fetch(&self.source.repo, &self.source.rev, env))
    }

    /// Refused unless GitHub says that the commit is on its repository's main and that its checks on Linux passed.
    /// Answers what its checks on macOS say where they have not passed.
    pub(crate) fn prove(&self, github: &dyn GitHub) -> Result<Option<String>, PinError> {
        let source = &self.source;
        let runs = source.prove(github)?;
        Ok(match source.outcome(&MACOS, &runs, github) {
            Ok(Outcome::Passed) => None,
            Ok(Outcome::Red(job)) => Some(format!("{self} is red on macOS: the job \"{job}\" failed")),
            Ok(Outcome::Open(newest)) => Some(format!("{self} has not passed on macOS, the newest run: {newest}")),
            Err(e) => Some(format!("GitHub did not say whether {self} passed on macOS: {e}")),
        })
    }
}

impl Source {
    /// Its repository's address.
    pub(crate) fn url(&self) -> String {
        format!("https://github.com/{}", self.repo)
    }

    /// Refused unless GitHub says that the commit is on its repository's main and that its checks on Linux passed.
    /// Answers every run of its.
    pub(crate) fn prove(&self, github: &dyn GitHub) -> Result<Vec<ActionsRun>, PinError> {
        let unread = |error| PinError::Unread {
            pin: self.clone(),
            error: Box::new(error),
        };
        if !github.contains(&self.repo, &self.rev, MAIN).map_err(unread)? {
            return Err(PinError::OffMain(self.clone()));
        }
        let runs = github.head_runs(&self.repo, &self.rev).map_err(unread)?;
        match self.outcome(&LINUX, &runs, github).map_err(unread)? {
            Outcome::Passed => Ok(runs),
            Outcome::Red(job) => Err(PinError::Red(self.clone(), job)),
            Outcome::Open(newest) => Err(PinError::Unchecked(self.clone(), newest)),
        }
    }

    /// What `checks` say of this commit's files, from the newest of their `runs` on main back: the first that passed or
    /// has a red job tells.
    fn outcome(&self, checks: &Checks, runs: &[ActionsRun], github: &dyn GitHub) -> Result<Outcome, GitHubError> {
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
    /// Their runs among `runs` at `source` on main, from its repository and no fork, newest first.
    fn among<'a>(&self, runs: &'a [ActionsRun], source: &Source) -> Vec<&'a ActionsRun> {
        let mut found: Vec<_> = runs
            .iter()
            .filter(|run| run.path == self.path && run.head_repo == source.repo.as_str() && run.head_sha == source.rev)
            .filter(|run| run.head_branch == MAIN && run.event != RunEvent::PullRequest)
            .collect();
        found.sort_by_key(|run| Reverse(run.id));
        found
    }
}

impl fmt::Display for Pin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.source.fmt(f)
    }
}

impl fmt::Display for Source {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}@{}", self.repo, self.rev)
    }
}
