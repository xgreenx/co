//! The names of the default branches, as GitHub told them of late.

use std::collections::BTreeMap;

use co_core::Repo;
use co_github::{
    GitHub,
    GitHubError,
};
use jiff::{
    SignedDuration,
    Timestamp,
};

/// How long a name stands: another branch can become the default one while the old one stays.
const STANDS: SignedDuration = SignedDuration::from_hours(1);

/// The name of the default branch of each repository that was asked for.
#[derive(Debug, Default)]
pub struct MainNames(BTreeMap<Repo, Named>);

/// A name, as GitHub told it.
#[derive(Debug)]
struct Named {
    name: String,
    asked: Timestamp,
}

impl MainNames {
    /// The name for `repo` at `now`: the kept one, or what `github` answers where none is kept or it is too old.
    pub fn of(
        &mut self,
        repo: &Repo,
        github: &impl GitHub,
        now: Timestamp,
    ) -> Result<String, GitHubError> {
        let kept = self.0.get(repo).filter(|kept| kept.asked + STANDS > now);
        if let Some(kept) = kept {
            return Ok(kept.name.clone());
        }
        let name = github.repo_default_branch(repo)?;
        self.keep(repo.clone(), name.clone(), now);
        Ok(name)
    }

    /// Keeps `name`, told at `asked`.
    pub fn keep(&mut self, repo: Repo, name: String, asked: Timestamp) {
        self.0.insert(repo, Named { name, asked });
    }

    /// The name last told for `repo`, however old.
    pub fn last(&self, repo: &Repo) -> Option<&str> {
        self.0.get(repo).map(|kept| kept.name.as_str())
    }

    /// Has the next look ask for that of `repo`.
    pub fn forget(&mut self, repo: &Repo) {
        self.0.remove(repo);
    }
}
