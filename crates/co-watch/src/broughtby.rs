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
    /// the answer. One question answers for a commit and the hundred before it.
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
        // The newest last.
        while let Some(newest) = commits.pop() {
            for landed in self.merged(repo, &newest, None)? {
                let asked = landed.commit == newest || commits.contains(&landed.commit);
                commits.retain(|commit| *commit != landed.commit);
                if let Some(pr) = landed.pr.filter(|_| asked) {
                    by.insert(landed.commit, pr);
                }
            }
        }
        Ok(by)
    }
}
