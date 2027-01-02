//! How a reader comes to the code of a repository at a commit.

use std::fmt;

use crate::{
    Repo,
    Sha,
};

/// The code of a repository at a commit, which `co code` reads in any folder: a clone is not needed. The commit has its full
/// id, since another may begin with the same signs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CodeAt<'c> {
    /// The repository.
    pub repo: &'c Repo,
    /// The commit.
    pub commit: &'c Sha,
}

impl CodeAt<'_> {
    /// What stands for the newest commit of a repository's default branch in place of a commit, whatever the name of that branch
    /// is: GitHub reads it so too.
    pub const NEWEST: &str = "HEAD";

    /// The command, before the names and places that it prints.
    pub fn command(&self) -> String {
        format!("co code --at {}@{}", self.repo, self.commit)
    }
}

impl fmt::Display for CodeAt<'_> {
    /// An order: a reader who is only told of the command goes on with git.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "Code is searched and read with `{} <name, file:lines or text>…`, in any folder, several at once. Do not use \
             `git grep`, `git show` or `sed` for it.",
            self.command()
        )
    }
}
