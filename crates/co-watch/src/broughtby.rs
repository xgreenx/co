//! Which pull request brought a commit to its branch, as GitHub tells it.

use std::collections::BTreeMap;

use co_core::{
    PullRequestRef,
    Repo,
    Sha,
};
use co_github::{
    GitHub,
    GitHubError,
};

/// Tells the pull requests behind commits.
pub(crate) trait BroughtBy {
    /// The request that brought each of `commits`, which stand on a branch of `repo`; one pushed without a request is not in
    /// the answer, and commits between them may be. One question answers for a commit and the hundred before it,
    /// so the newest last costs the fewest; the answer is the same in any order.
    fn brought_by(
        &self,
        repo: &Repo,
        commits: Vec<Sha>,
    ) -> Result<BTreeMap<Sha, PullRequestRef>, GitHubError>;
}

impl<G: GitHub> BroughtBy for G {
    fn brought_by(
        &self,
        repo: &Repo,
        mut commits: Vec<Sha>,
    ) -> Result<BTreeMap<Sha, PullRequestRef>, GitHubError> {
        let mut by = BTreeMap::new();
        while let Some(newest) = commits.pop() {
            for landed in self.merged(repo, newest.as_str(), None)? {
                commits.retain(|commit| *commit != landed.commit);
                by.extend(landed.pr.map(|pr| (landed.commit, pr)));
            }
        }
        Ok(by)
    }
}
