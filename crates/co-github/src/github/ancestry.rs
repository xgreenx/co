//! Whether one commit of a repository holds another, as git tells it.

use co_core::{Done, RunError};

/// What git tells of a commit and the one it may hold.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Holds {
    /// The older commit is in the newer one's history, or is that commit.
    Yes,
    /// It is not.
    No,
    /// The repository has no commit by one of the two names.
    NotHere,
}

/// A repository that tells which of its commits holds which.
pub trait Ancestry {
    /// git with `args` in the repository, however it ended.
    fn ran(&self, args: &[&str]) -> Result<Done, RunError>;

    /// The full id of the commit `rev` names; none when the repository has no commit by that name.
    fn named(&self, rev: &str) -> Result<Option<String>, RunError> {
        let rev = format!("{rev}^{{commit}}");
        let done = self.ran(&["rev-parse", "--verify", "--quiet", "--end-of-options", &rev])?;
        // For an unknown name `--quiet` writes nothing; for an object it cannot read git exits 1 too, with its error.
        if done.code == Some(1) && done.stderr.is_empty() {
            return Ok(None);
        }
        let done = done.checked()?;
        Ok(Some(String::from_utf8_lossy(&done.stdout).trim().to_owned()))
    }

    /// Whether `newer` holds `older`; an error when git could not tell.
    fn holds(&self, newer: &str, older: &str) -> Result<Holds, RunError> {
        let done = self.ran(&["merge-base", "--is-ancestor", "--end-of-options", older, newer])?;
        match done.code {
            Some(1) => return Ok(Holds::No),
            // For a name it does not know and for a failure of its own alike.
            Some(128) => {}
            _ => return done.checked().map(|_| Holds::Yes),
        }
        for name in [older, newer] {
            if self.named(name)?.is_none() {
                return Ok(Holds::NotHere);
            }
        }
        done.checked().map(|_| Holds::Yes)
    }
}
