//! The workflow runs somebody waits on, and those of a release.

use crate::hook::{
    logged::Untold,
    notices::{
        Teller,
        waiting::Item,
    },
    released::{
        Approved,
        Ended,
    },
};
use co_core::{
    Refusal,
    Repo,
    Sha,
};
use co_github::GitHub;
use co_messages::messages::record::Wake;
use std::collections::BTreeSet;

impl<G: GitHub> Teller<G> {
    /// Reads each run of `repo` somebody waits on, and logs what it changes: no GitHub call when there is none. One that
    /// does not read keeps no other from being read.
    pub(crate) fn awaited(&self, repo: &Repo) -> Result<(), Untold> {
        let mut untold = Ok(());
        for run in self.settles.runs().iter().filter(|run| run.repo == *repo) {
            let read = self.github.run_stand(run).map_err(Refusal::from);
            if let Err(e) = read.and_then(|stand| self.settles.run_moved(run, &stand)) {
                tracing::warn!(url = %run, error = %e, "co watch.github: a run somebody waits on was not followed");
                untold = Err(Untold);
            }
        }
        untold
    }

    /// Wakes the team lead of the task in which a release operator approved a release of `repo` at `sha`, once every run its
    /// tag started ended, passed or failed: the rollout, or the repair, is due then. GitHub is read once, and not at all when no open
    /// task holds such an approve.
    pub(crate) fn released(&mut self, repo: &Repo, sha: &Sha) -> Result<(), Untold> {
        let set = self.reads.settings.now();
        let approved = self.reads.present(|index, present| {
            Approved::at(index, sha, &set.config.roles, present)
        });
        let Approved(approved) = approved.map_err(|e| {
            tracing::warn!(%repo, %sha, error = %e, "co watch.github: the releases approved were not read");
            Untold
        })?;
        if approved.is_empty() {
            return Ok(());
        }
        let runs = self.github.head_runs(repo, sha).map_err(|e| {
            tracing::warn!(%repo, %sha, error = %e, "co watch.github: a release's runs were not read");
            Untold
        })?;
        for (release, linked) in &approved {
            if let Some(ended) = Ended::of(release, &runs) {
                self.log.once(
                    &linked.to,
                    &format!("{}: {ended}", linked.task),
                    Wake::Now,
                )?;
            }
        }
        Ok(())
    }

    /// Reads each run somebody waits on.
    pub(crate) fn awaited_runs(&mut self) {
        let repos: BTreeSet<Repo> = self
            .settles
            .runs()
            .into_iter()
            .map(|run| run.repo)
            .collect();
        for repo in repos {
            self.heard(Item::Awaited(repo));
        }
    }
}
