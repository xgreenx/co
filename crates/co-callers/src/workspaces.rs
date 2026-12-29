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

/// Where a workspace stands in a commit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Root {
    /// Its folder: `""` or one that ends with `/`.
    pub(crate) folder: String,
    /// Whether the commit holds its `Cargo.lock`; else cargo chooses the versions.
    pub(crate) locked: bool,
}

/// The workspaces in a commit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Workspaces {
    /// Each, the outermost first.
    pub(crate) each: Vec<Root>,
    /// Whether the commit names submodules, whose files a workspace may ask for.
    pub(crate) linked: bool,
}

impl Workspaces {
    /// Those of `commit`, which the repository at `clone` holds: each folder with a `Cargo.toml` that has a `Cargo.lock` beside
    /// it or stands below no other.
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
        let mut each: Vec<Root> = Vec::new();
        let mut outermost: Option<&str> = None;
        // Sorted, what lies below a folder stands right behind it.
        for folder in packages {
            let locked = locks.contains(folder);
            let is_below = outermost.is_some_and(|above| folder.starts_with(above));
            if !is_below {
                outermost = Some(folder);
            }
            if locked || !is_below {
                each.push(Root {
                    folder: folder.to_owned(),
                    locked,
                });
            }
        }
        // The first has to compile: of two as deep, that is one whose versions are fixed.
        each.sort_by_key(|one| (one.folder.matches('/').count(), !one.locked));
        Ok(Workspaces {
            each,
            linked: paths.iter().any(|path| path == MODULES),
        })
    }
}
