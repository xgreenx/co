//! The commit of co's own repository a company runs: the `co-cli` line of the main checkout's [`PIN`], and GitHub's
//! word that this commit is on that repository's main and that its files passed the checks. Beside it may stand the
//! release that holds the program GitHub built of it, or the word that this machine built it.

use std::{
    fmt,
    iter,
    path::Path,
};

use co_core::{
    Env,
    Repo,
    company::PROGRAM_REPOSITORY,
};
use co_github::{
    Commit,
    CommitError,
    GitHub,
};
use serde::Deserialize;
use toml::de::Error as TomlError;

use super::{
    fetch::{
        FetchError,
        Release,
        Sum,
        Version,
    },
    proofs::Versions,
};

/// The folder whose crate names the commit, with the toolchain that builds it.
pub(crate) const FOLDER: &str = "build/co";
/// The manifest that names it.
pub(crate) const PIN: &str = "build/co/Cargo.toml";
/// The lock file of its workspace.
pub(crate) const LOCKED: &str = "build/co/Cargo.lock";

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
    #[error(
        "{PIN} names {0}, but the company's settings take co from {PROGRAM_REPOSITORY}"
    )]
    Elsewhere(Repo),
    /// GitHub does not say that the commit is on main with its checks passed.
    #[error(transparent)]
    Unproven(#[from] CommitError),
}

/// A commit of the repository that holds co's code.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Pin {
    /// The commit.
    source: Commit,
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

impl Pin {
    /// The commit `manifest` names; none when its `co-cli` is a folder of the checkout.
    pub(crate) fn of(manifest: &str) -> Result<Option<Pin>, PinError> {
        let Manifest {
            package,
            dependencies,
        } = toml::from_str(manifest)?;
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
            (Some(repo), Ok(_)) if repo.as_str() != PROGRAM_REPOSITORY => {
                Err(PinError::Elsewhere(repo))
            }
            (Some(repo), Ok(rev)) => Ok(Some(Pin {
                source: Commit { repo, rev },
                release: package.and_then(|package| package.metadata.co),
            })),
            _ => Err(PinError::Line),
        }
    }

    /// The commit.
    pub(crate) fn source(self) -> Commit {
        self.source
    }

    /// The commit's 40 characters.
    pub(crate) fn rev(&self) -> &str {
        self.source.rev.as_str()
    }

    /// The version that holds its program; none where the manifest names none.
    pub(crate) fn version(&self) -> Option<&Version> {
        self.release.as_ref().map(|release| release.version())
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

    /// Whether its program is one that this machine built.
    pub(crate) fn is_ours(&self) -> bool {
        self.release
            .as_ref()
            .is_some_and(|release| release.is_ours())
    }

    /// Lays its program at `to` ([`Release::lay`]); none where the manifest names no release.
    pub(crate) fn lay(
        &self,
        github: &dyn GitHub,
        env: &Env,
        versions: &Versions,
        to: &Path,
    ) -> Option<Result<(), FetchError>> {
        self.release
            .as_ref()
            .map(|release| release.lay(&self.source, github, env, versions, to))
    }

    /// Refused unless GitHub says that the commit is on its repository's main and that its checks passed.
    pub(crate) fn prove(&self, github: &dyn GitHub) -> Result<(), PinError> {
        Ok(self.source.prove(github)?)
    }
}

impl fmt::Display for Pin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.source.fmt(f)
    }
}
