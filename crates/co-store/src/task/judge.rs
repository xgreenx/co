//! Whose merge a pull request is, judged one way for its merge and for all that tell of it.

use std::fmt;

use co_core::{Changed, Critical, Decision, MergeTable, PullRequestRef, Repo, Ruling, Verdict};
use co_github::{FileDiff, GitHub, GitHubError};
use indexmap::IndexMap;

use super::{Carries, Turns};

/// Each check that an approve counted at a pull request's head says, by its reviewer's role.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Said(Vec<(String, String)>);

impl Said {
    /// Whether an approve of `role` says `check`.
    pub fn holds(&self, role: &str, check: &str) -> bool {
        self.0.iter().any(|(by, said)| by == role && said == check)
    }

    /// Whose merge a change of `files` in `repo` is by `table`, where these checks count at its head.
    pub fn ruling(&self, table: &MergeTable, repo: &Repo, files: &[FileDiff]) -> Ruling {
        let changed: Vec<Changed<'_>> = files.iter().map(Changed::from).collect();
        table.ruling(repo, &changed, |role, check| self.holds(role, check))
    }
}

impl<C: Carries + ?Sized> Turns<'_, '_, C> {
    /// The checks that count at `sha` of the PR `url`: each role's last verdict there says them, where it approves.
    pub fn said(&mut self, url: &str, sha: Option<&str>) -> Result<Said, C::Error> {
        let last: IndexMap<&str, &Verdict> = self
            .ballots(url, sha, None)?
            .into_iter()
            .map(|((_, role), verdict)| (role, verdict))
            .collect();
        let approves = last.into_iter().filter(|(_, last)| last.decision == Decision::Approve);
        let checks =
            approves.flat_map(|(role, last)| last.checks.iter().map(move |check| (role.to_owned(), check.clone())));
        Ok(Said(checks.collect()))
    }
}

/// Who merges: the merge table over the files GitHub lists.
pub struct Judge<'a, G: ?Sized> {
    /// The table.
    pub table: &'a MergeTable,
    /// What lists the files.
    pub github: &'a G,
}

impl<G: ?Sized> fmt::Debug for Judge<'_, G> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Judge")
            .field("table", self.table)
            .finish_non_exhaustive()
    }
}

impl<G: GitHub + ?Sized> Judge<'_, G> {
    /// Whose merge `pr` is, when `said` holds the checks that count at its head. A list of files GitHub may have cut
    /// short leaves it to the owner.
    pub fn ruling(&self, pr: &PullRequestRef, said: &Said) -> Result<Ruling, GitHubError> {
        match self.github.pr_files(pr) {
            Err(GitHubError::Capped { .. }) => Ok(Ruling::Owner(Critical::Unlisted)),
            read => Ok(said.ruling(self.table, &pr.repo, &read?)),
        }
    }
}
