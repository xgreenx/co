//! Which git is new enough for `co`.

use std::{
    fmt::{
        self,
        Display,
        Formatter,
    },
    str::FromStr,
};

use thiserror::Error;

/// A version of git, by the two numbers that tell what it can do.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct GitVersion(u32, u32);

impl GitVersion {
    /// The oldest that `co` works with: it makes the tasks' branch and folder in one step, and takes a commit's files
    /// without their attributes.
    pub const OLDEST: GitVersion = GitVersion(2, 42);
}

/// A text is not what `git version` prints.
#[derive(Debug, Error)]
#[error("no version of git")]
pub struct NoGitVersion;

impl FromStr for GitVersion {
    type Err = NoGitVersion;

    /// Reads `git version 2.39.5 (Apple Git-154)`.
    fn from_str(said: &str) -> Result<GitVersion, NoGitVersion> {
        let version = said.strip_prefix("git version ").ok_or(NoGitVersion)?;
        let mut numbers = version.split('.').map(str::parse);
        match (numbers.next(), numbers.next()) {
            (Some(Ok(major)), Some(Ok(minor))) => Ok(GitVersion(major, minor)),
            _ => Err(NoGitVersion),
        }
    }
}

impl Display for GitVersion {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}", self.0, self.1)
    }
}
