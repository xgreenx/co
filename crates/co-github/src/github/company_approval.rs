//! The approval that the company gives from the owner's account, whose login GitHub shows for the owner's own too.

use std::fmt;

use co_core::Sha;

use crate::github::login::Login;

/// The commit of such an approval. Its text is the record of who gave it: what [`fmt::Display`] writes, [`Self::of`] takes
/// back, and no other text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CompanyApproval(pub(crate) Sha);

impl CompanyApproval {
    /// What stands ahead of the commit.
    const BEFORE: &str = "Approved at ";
    /// What stands behind it.
    const BEHIND: &str = " by the company agent.";

    /// The one that `author` wrote as `body`; none under another login than the owner's, and none where anything more or
    /// less stands there.
    pub(crate) fn of(author: &Login, body: &str) -> Option<CompanyApproval> {
        let commit = body
            .strip_prefix(Self::BEFORE)?
            .strip_suffix(Self::BEHIND)?;
        let commit = commit.parse().ok()?;
        author.is_owner().then_some(CompanyApproval(commit))
    }
}

impl fmt::Display for CompanyApproval {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}{}{}", Self::BEFORE, self.0, Self::BEHIND)
    }
}
