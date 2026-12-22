//! The commit of co's own repository a company runs: the `co-cli` line of the main checkout's [`PIN`], and GitHub's
//! word that this commit is on that repository's main with its checks passed.

use std::fmt;

use co_core::Repo;
use co_core::company::PROGRAM_REPOSITORY;
use co_github::{ActionsRun, Conclusion, GitHub, GitHubError};
use serde::Deserialize;

/// The folder whose crate names the commit, with the toolchain that builds it.
pub(super) const FOLDER: &str = "build/co";
/// The manifest that names it.
pub(super) const PIN: &str = "build/co/Cargo.toml";
/// The branch the commit is on.
const MAIN: &str = "main";
/// The workflow whose run on [`MAIN`] checks a commit.
const CHECKS: &str = ".github/workflows/ci.yml";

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
    /// Its checks have not passed.
    #[error("{0} has no run of {CHECKS} on main that ended in success; the newest: {1}")]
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

    /// Refused unless GitHub says that the commit is on its repository's main and that the newest run of the checks
    /// there ended in success. A pull request's run of the same commit is none of main's.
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
        let newest = runs.iter().filter(|run| self.checks(run)).max_by_key(|run| run.id);
        match newest {
            Some(run) if run.completed() && run.conclusion == Some(Conclusion::Success) => Ok(()),
            Some(run) => {
                let ended = run.conclusion.as_ref().filter(|_| run.completed());
                let state = ended.map_or_else(|| run.status.clone(), ToString::to_string);
                Err(PinError::Unchecked(self.clone(), state))
            }
            None => Err(PinError::Unchecked(self.clone(), "none".to_owned())),
        }
    }

    /// Whether `run` checked this commit on its repository's main.
    fn checks(&self, run: &ActionsRun) -> bool {
        run.path == CHECKS
            && run.head_branch == MAIN
            && run.head_repo == self.repo.as_str()
            && run.head_sha == self.rev
            && run.event != "pull_request"
    }
}

impl fmt::Display for Pin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}@{}", self.repo, self.rev)
    }
}
