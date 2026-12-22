//! The commit of co's own repository a company runs: the `co-cli` line of the main checkout's [`PIN`], and GitHub's
//! word that this commit is on that repository's main and that its files passed the checks.

use std::cmp::Reverse;
use std::fmt;

use co_core::Repo;
use co_core::company::PROGRAM_REPOSITORY;
use co_github::{ActionsRun, Conclusion, GitHub, GitHubError, JobAttempt, Merged};
use serde::Deserialize;

/// The folder whose crate names the commit, with the toolchain that builds it.
pub(super) const FOLDER: &str = "build/co";
/// The manifest that names it.
pub(super) const PIN: &str = "build/co/Cargo.toml";
/// The branch the commit is on.
const MAIN: &str = "main";
/// The workflow whose run checks a commit.
const CHECKS: &str = ".github/workflows/ci.yml";
/// Its job that passes when every other one did, so it fails too where a job got no machine.
const GATE: &str = "ci";
/// The event of a pull request's run.
const REQUEST: &str = "pull_request";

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
    #[error(
        "{0} has no run of {CHECKS} on main that ended in success, the newest: {1}, and no pull request whose passed \
         run tested the same files"
    )]
    Unchecked(Pin, String),
}

/// A commit of the repository that holds co's code.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pin {
    /// The repository.
    repo: Repo,
    /// The commit's 40 characters.
    rev: String,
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

/// What a run of the checks says of the files it tested.
#[derive(Debug, PartialEq, Eq)]
enum Outcome {
    /// [`GATE`] passed in its newest attempt, and no job is red.
    Passed,
    /// This job failed.
    Red(String),
    /// Neither: it waits, runs, or a job got no machine.
    Open,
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
        let whole = rev.len() == 40 && rev.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
        let repo = git
            .strip_prefix("https://github.com/")
            .and_then(|name| name.parse::<Repo>().ok());
        match repo {
            Some(repo) if whole && repo.as_str() != PROGRAM_REPOSITORY => Err(PinError::Elsewhere(repo)),
            Some(repo) if whole => Ok(Some(Pin { repo, rev })),
            _ => Err(PinError::Line),
        }
    }

    /// The commit's 40 characters.
    pub fn rev(&self) -> &str {
        &self.rev
    }

    /// Its repository's address.
    pub fn url(&self) -> String {
        format!("https://github.com/{}", self.repo)
    }

    /// Refused unless GitHub says that the commit is on its repository's main and that its checks passed. From the
    /// newest of its runs on main back, one that passed proves it and one with a red job refuses it; where none says
    /// either, a pull request's passed run on the same files proves it.
    pub fn prove(&self, github: &dyn GitHub) -> Result<(), PinError> {
        let unread = |error| PinError::Unread {
            pin: self.clone(),
            error: Box::new(error),
        };
        let repo = self.repo.as_str();
        if !github.contains(repo, &self.rev, MAIN).map_err(unread)? {
            return Err(PinError::OffMain(self.clone()));
        }
        let runs = github.head_runs(repo, &self.rev).map_err(unread)?;
        let own = self.checks(&runs, &self.rev, |run| run.head_branch == MAIN && run.event != REQUEST);
        for run in &own {
            match self.outcome(run, github).map_err(unread)? {
                Outcome::Passed => return Ok(()),
                Outcome::Red(job) => return Err(PinError::Red(self.clone(), job)),
                Outcome::Open => {}
            }
        }
        for merged in github.merged_with(repo, &self.rev).map_err(unread)? {
            if self.tested(&merged, github).map_err(unread)? {
                return Ok(());
            }
        }
        let state = own.first().map_or_else(|| "none".to_owned(), |run| run.state());
        Err(PinError::Unchecked(self.clone(), state))
    }

    /// Whether the checks of `merged` passed on this commit's files. GitHub tests a pull request merged into its base:
    /// where its head holds the commit this one follows, that is the head itself, and here it has this commit's tree.
    fn tested(&self, merged: &Merged, github: &dyn GitHub) -> Result<bool, GitHubError> {
        let repo = self.repo.as_str();
        let head = &merged.head_sha;
        if merged.commit != self.rev
            || merged.base != MAIN
            || github.tree(repo, head)? != github.tree(repo, &self.rev)?
        {
            return Ok(false);
        }
        let parents = github.parents(repo, &self.rev)?;
        let Some(before) = parents.first() else {
            return Ok(false);
        };
        if !github.contains(repo, before, head)? {
            return Ok(false);
        }
        let runs = github.head_runs(repo, head)?;
        match self.checks(&runs, head, |run| run.event == REQUEST).first() {
            Some(run) => Ok(self.outcome(run, github)? == Outcome::Passed),
            None => Ok(false),
        }
    }

    /// The runs of the checks at `sha`, from this repository and no fork, that are one of `which`, newest first.
    fn checks<'a>(
        &self,
        runs: &'a [ActionsRun],
        sha: &str,
        which: impl Fn(&ActionsRun) -> bool,
    ) -> Vec<&'a ActionsRun> {
        let mut checks: Vec<_> = runs
            .iter()
            .filter(|run| run.path == CHECKS && run.head_repo == self.repo.as_str() && run.head_sha == sha)
            .filter(|run| which(run))
            .collect();
        checks.sort_by_key(|run| Reverse(run.id));
        checks
    }

    /// What `run` says of the files. Its own conclusion does not tell: GitHub ends it as cancelled where one job got no
    /// machine, though another try at that job passed.
    fn outcome(&self, run: &ActionsRun, github: &dyn GitHub) -> Result<Outcome, GitHubError> {
        let attempts = github.job_attempts(self.repo.as_str(), run.id)?;
        if let Some(job) = Pin::red(&attempts) {
            return Ok(Outcome::Red(job.to_owned()));
        }
        let passed = attempts
            .iter()
            .any(|job| job.name == GATE && job.attempt == run.attempt && job.conclusion == Some(Conclusion::Success));
        Ok(if passed { Outcome::Passed } else { Outcome::Open })
    }

    /// A job that failed: one whose last ended attempt on a machine neither passed nor was skipped. A later attempt
    /// that got no machine says nothing about the files.
    fn red(attempts: &[JobAttempt]) -> Option<&str> {
        let ended = || {
            let ran = attempts.iter().filter(|job| job.machine && job.name != GATE);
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
