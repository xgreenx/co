//! The workspaces of cargo that a commit holds, read from the names of its files: nothing is checked out for it.

use crate::texts::Files;
use co_core::{
    CommandRunner,
    RunError,
    Sha,
};
use std::{
    collections::BTreeSet,
    path::Path,
};

/// Why cargo has nothing to compile at a commit.
#[derive(Debug, thiserror::Error)]
pub enum NoWorkspace {
    /// None of its files is a `Cargo.toml`.
    #[error("this repository holds no Rust code")]
    NoRust,
    /// Its packages are pinned to no versions.
    #[error(
        "this repository holds a `Cargo.toml` and no `Cargo.lock` beside one: commit it"
    )]
    NoLock,
    /// Git gave no answer.
    #[error(transparent)]
    Run(#[from] RunError),
}

/// The folder of each workspace in a commit, the outermost first: `""` or one that ends with `/`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Workspaces(pub(crate) Vec<String>);

impl Workspaces {
    /// Those of `commit`, which the repository at `clone` holds: cargo keeps a `Cargo.lock` beside its `Cargo.toml`, and
    /// builds none without.
    pub(crate) fn of(
        clone: &Path,
        commit: &Sha,
        runner: &dyn CommandRunner,
    ) -> Result<Workspaces, NoWorkspace> {
        let files = Files {
            clone,
            commit,
            runner,
        };
        Workspaces::among(&files.paths()?)
    }

    /// Those of a commit whose files are at `paths`.
    pub(crate) fn among(paths: &[String]) -> Result<Workspaces, NoWorkspace> {
        let of_name = |name: &str| -> BTreeSet<&str> {
            let folders = paths.iter().filter_map(|path| path.strip_suffix(name));
            folders
                .filter(|folder| folder.is_empty() || folder.ends_with('/'))
                .collect()
        };
        let (packages, locks) = (of_name("Cargo.toml"), of_name("Cargo.lock"));
        if packages.is_empty() {
            return Err(NoWorkspace::NoRust);
        }
        let mut folders: Vec<String> = locks
            .intersection(&packages)
            .map(|folder| (*folder).to_owned())
            .collect();
        if folders.is_empty() {
            return Err(NoWorkspace::NoLock);
        }
        folders.sort_by_key(|folder| folder.matches('/').count());
        Ok(Workspaces(folders))
    }
}
