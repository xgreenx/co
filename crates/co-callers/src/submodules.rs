//! The repositories that a commit names by their commits, in folders of its own files.

use std::{
    fmt,
    path::{
        Component,
        Path,
        PathBuf,
    },
    str::FromStr,
};

use co_core::Sha;

/// One of them, with a repository that holds its commit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Submodule {
    path: String,
    /// Its commit.
    pub commit: Sha,
    /// The git folder that holds the commit.
    pub git_dir: PathBuf,
}

/// It lies in no folder of its own below the files of the commit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("no submodule: a commit, a path below the files and a git folder, a line each")]
pub struct NoSubmodule;

impl Submodule {
    /// The one at `path`, which whoever wrote the commit chose: it leads out of the files nowhere, nor into git's own.
    pub fn at(
        path: &str,
        commit: Sha,
        git_dir: PathBuf,
    ) -> Result<Submodule, NoSubmodule> {
        if !Submodule::may_lie_at(path) {
            return Err(NoSubmodule);
        }
        Ok(Submodule {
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
    pub fn path(&self) -> &str {
        &self.path
    }
}

impl fmt::Display for Submodule {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}\n{}\n{}",
            self.commit,
            self.path,
            self.git_dir.display()
        )
    }
}

impl FromStr for Submodule {
    type Err = NoSubmodule;

    fn from_str(text: &str) -> Result<Submodule, NoSubmodule> {
        let mut lines = text.splitn(3, '\n');
        let mut line = || lines.next().ok_or(NoSubmodule);
        let commit = line()?.parse().map_err(|_| NoSubmodule)?;
        let path = line()?;
        Submodule::at(path, commit, line()?.into())
    }
}
