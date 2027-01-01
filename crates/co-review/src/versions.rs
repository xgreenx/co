//! The request that moves the company to another version of `co` and nothing else: it needs no review at the commit that the
//! daemon made and tried, while every merge that it brings had its own.

use co_core::{
    PullRequestRef,
    Refusal,
    Sha,
    VersionMove,
    VersionTried,
};
use co_github::GitHub;
use co_store::{
    store::ReadStore,
    task::{
        Judge,
        Tasks as _,
    },
};

use crate::company::{
    Company,
    CompanyError,
};

impl<S: AsRef<ReadStore>> Company<'_, S> {
    /// Refused where `pr` is to merge at `head` with no review, as a version that was tried there, and a fact fails on which it
    /// may: the settings still say so, and [`Judge::unfit`] finds nothing. Any other request passes.
    pub fn version_stands(
        &mut self,
        github: &impl GitHub,
        pr: &PullRequestRef,
        head: &Sha,
    ) -> Result<(), CompanyError> {
        let listing = self.store.as_ref().tasks()?;
        let task = listing.task_of(&pr.into());
        match task.and_then(|task| task.version_tried(pr, Some(head))) {
            Some(moves) => self.takes_move(github, pr, moves),
            None => Ok(()),
        }
    }

    /// Refused, with the fact that fails, where `pr` may not make the move `moves` with no review.
    fn takes_move(
        &mut self,
        github: &impl GitHub,
        pr: &PullRequestRef,
        moves: &VersionMove,
    ) -> Result<(), CompanyError> {
        let table = &self.config.approvals.merge;
        if !table.takes_tried_versions(&pr.repo) {
            return Err(Refusal::new(format!(
                "`unreviewed_versions` of [gate.merge] does not name {}",
                pr.repo
            ))
            .into());
        }
        let judge = Judge { table, github };
        match judge.unfit(moves, &self.stored_reviews(github))? {
            Some(fact) => Err(Refusal::new(fact).into()),
            None => Ok(()),
        }
    }
}

impl Company<'_> {
    /// Has `pr`, which a task links, need no review at the head that `tried` names. Refused, with the fact that fails, where
    /// [`Company::version_stands`] would refuse its merge. Said before, nothing is written.
    pub fn takes_version(
        &mut self,
        github: &impl GitHub,
        pr: &PullRequestRef,
        tried: VersionTried,
    ) -> Result<(), CompanyError> {
        self.takes_move(github, pr, &tried.moves)?;
        let store = self.store;
        store.write(|write| {
            let listing = write.tasks()?;
            let task = self.linking(&listing, pr)?;
            if task.version_tried(pr, Some(&tried.head)) != Some(&tried.moves) {
                self.append(write, &task.id, tried.clone().into(), None)?;
            }
            Ok(())
        })
    }
}
