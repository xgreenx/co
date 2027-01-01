//! The repositories that a commit names by their commits, in folders of its own files.

use std::path::{
    Component,
    Path,
    PathBuf,
};

use co_core::Sha;

/// One of them, with a repository that holds its commit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Submodule {
    path: String,
    /// Its commit.
    pub(crate) commit: Sha,
    /// The git folder that holds the commit.
    pub(crate) git_dir: PathBuf,
}

impl Submodule {
    /// The one at `path`, which whoever wrote the commit chose; none where that leads out of the files or into git's own.
    pub(crate) fn at(path: &str, commit: Sha, git_dir: PathBuf) -> Option<Submodule> {
        Submodule::may_lie_at(path).then(|| Submodule {
            path: path.to_owned(),
            commit,
            git_dir,
        })
    }

    /// Whether one may lie at `path`: below the files, and not in git's own.
    pub(crate) fn may_lie_at(path: &str) -> bool {
        let mut parts = Path::new(path).components();
        let is_below = parts.all(|part| match part {
            Component::Normal(name) => !name.eq_ignore_ascii_case(".git"),
            _ => false,
        });
        is_below && !path.is_empty() && !path.contains('\n')
    }

    /// Its folder among the files of the commit.
    pub(crate) fn path(&self) -> &str {
        &self.path
    }
}
