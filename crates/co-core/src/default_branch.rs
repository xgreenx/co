//! The default branch of a repository: the one that its changes go into.

use std::{
    fmt,
    fs,
};

use crate::GitDir;

/// Where a clone keeps the branches of origin as it last heard of them.
const ORIGIN: &str = "refs/remotes/origin/";
/// Where a repository keeps its own branches.
const HEADS: &str = "refs/heads/";
/// Which of origin's branches a clone took for the default one when it was made, or was told since.
pub const ORIGIN_HEAD: &str = "refs/remotes/origin/HEAD";
/// What to do about a clone that was never told of it.
pub const ORIGIN_UNTOLD: &str = "this clone does not know origin's default branch: `git remote set-head origin -a` asks for it";
/// How a git file says that it names another ref.
const REF: &str = "ref: ";

/// The default branch of a repository, and who named it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DefaultBranch {
    /// Its name, such as `trunk`.
    pub name: String,
    /// Who named it.
    pub by: NamedBy,
}

/// Who says which branch of a repository is the default one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NamedBy {
    /// The settings, for a repository that stands on this computer alone.
    Settings,
    /// GitHub, which holds the repository.
    GitHub,
    /// The clone, as origin told it once: it can be old.
    Clone,
}

impl fmt::Display for NamedBy {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            NamedBy::Settings => "the settings",
            NamedBy::GitHub => "GitHub",
            NamedBy::Clone => "the clone",
        })
    }
}

impl DefaultBranch {
    /// Its full name in a clone: the repository's own branch where no origin holds it, else origin's as last fetched.
    pub fn in_clone(&self) -> String {
        match self.by {
            NamedBy::Settings => format!("{HEADS}{}", self.name),
            NamedBy::GitHub | NamedBy::Clone => format!("{ORIGIN}{}", self.name),
        }
    }
}

impl GitDir {
    /// The default branch of origin as the clone was told of it; none where it was not. `git remote set-head origin -a`
    /// asks origin for it.
    pub fn origin_main(&self) -> Option<DefaultBranch> {
        let told = fs::read_to_string(self.common.join(ORIGIN_HEAD)).ok()?;
        let name = told.trim_end().strip_prefix(REF)?.strip_prefix(ORIGIN)?;
        Some(DefaultBranch {
            name: name.to_owned(),
            by: NamedBy::Clone,
        })
    }
}
