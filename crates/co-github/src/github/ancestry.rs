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

    /// Whether `newer` holds `older`; an error when git could not tell.
    fn holds(&self, newer: &str, older: &str) -> Result<Holds, RunError> {
        let done = self.ran(&["merge-base", "--is-ancestor", "--end-of-options", older, newer])?;
        match done.code {
            code if code != Some(0) => return Ok(Holds::No),
            // For a name it does not know and for a failure of its own alike: `rev-parse` tells them apart.
            Some(128) => {}
            _ => return done.checked().map(|_| Holds::Yes),
        }
        for name in [older, newer] {
            let named = format!("{name}^{{commit}}");
            let known = self.ran(&["rev-parse", "--verify", "--quiet", "--end-of-options", &named])?;
            if known.code == Some(1) {
                return Ok(Holds::NotHere);
            }
            known.checked()?;
        }
        done.checked().map(|_| Holds::Yes)
    }
}
