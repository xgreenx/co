//! What the owner's decisions say of a request that names one, as the store and GitHub tell the daemon.

use std::sync::Arc;

use co_core::{
    DecisionId,
    PullRequestRef,
    Refusal,
    Repo,
};
use co_github::{
    FileDiff,
    Gh,
    GitHubError,
};
use co_review::company::Company;
use co_store::{
    settings::Settings,
    store::ReadStore,
    task::{
        Judge,
        Pin,
    },
};
use co_watch::unsaid::KnowsYes;

use super::Daemon;

/// What the decisions of the owner say of the requests that name them.
struct Decided {
    store: Arc<ReadStore>,
    settings: Settings,
    github: Arc<Gh>,
}

impl KnowsYes for Decided {
    fn asks_covers(&self, pr: &PullRequestRef, id: DecisionId) -> Result<bool, Refusal> {
        let set = self.settings.now();
        let company = Company::watcher(&set.config, &set.build, &*self.store);
        Ok(company.asks_covers(pr, id)?)
    }

    fn holds(&self, pr: &PullRequestRef, id: DecisionId) -> Result<bool, Refusal> {
        let set = self.settings.now();
        let company = Company::watcher(&set.config, &set.build, &*self.store);
        Ok(company.asks_word(pr, id)?.is_some())
    }

    fn pin(&self, repo: &Repo, files: &[FileDiff]) -> Result<Pin, GitHubError> {
        let set = self.settings.now();
        let mut company = Company::watcher(&set.config, &set.build, &*self.store);
        let judge = Judge {
            table: &set.config.approvals.merge,
            github: &*self.github,
        };
        judge.pin(repo, files, &company.stored_reviews(&*self.github))
    }
}

impl Daemon {
    /// What tells whether a decision of the owner waits for others to say that it covers a request.
    pub(crate) fn yes(&self) -> Arc<dyn KnowsYes> {
        Arc::new(Decided {
            store: Arc::clone(self.store.reading()),
            settings: self.settings.clone(),
            github: self.github(),
        })
    }
}
