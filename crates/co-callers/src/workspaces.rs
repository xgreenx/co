//! The workspaces of cargo that a commit holds, read from the names of its files: nothing is checked out for it.

use crate::{
    libraries::MODULES,
    texts::Files,
};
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
    /// Git gave no answer.
    #[error(transparent)]
    Run(#[from] RunError),
}

/// The workspaces in a commit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Workspaces {
    /// The folder of each, the outermost first: `""` or one that ends with `/`.
    pub(crate) folders: Vec<String>,
    /// Whether the commit holds the `Cargo.lock` of each; else it holds none, and cargo chooses the versions.
    pub(crate) locked: bool,
    /// Whether the commit names submodules, whose files a workspace may ask for.
    pub(crate) linked: bool,
}

impl Workspaces {
    /// Those of `commit`, which the repository at `clone` holds: cargo keeps a `Cargo.lock` beside its `Cargo.toml`.
    /// Where none is there, each `Cargo.toml` below no other is one.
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
        let locked = !folders.is_empty();
        if !locked {
            // Sorted, what lies below a folder stands right behind it.
            for folder in &packages {
                if !folders
                    .last()
                    .is_some_and(|above| folder.starts_with(above))
                {
                    folders.push((*folder).to_owned());
                }
            }
        }
        folders.sort_by_key(|folder| folder.matches('/').count());
        Ok(Workspaces {
            folders,
            locked,
            linked: paths.iter().any(|path| path == MODULES),
        })
    }
}
