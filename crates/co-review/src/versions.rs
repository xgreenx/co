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
    /// The fact that fails of the move `moves`, by which it needs its reviews; none where each holds.
    fn unfit(
        &mut self,
        github: &impl GitHub,
        moves: &VersionMove,
    ) -> Result<Option<String>, CompanyError> {
        let table = &self.config.approvals.merge;
        let judge = Judge { table, github };
        Ok(judge.unfit(moves, &self.stored_reviews(github))?)
    }
}

impl Company<'_> {
    /// Refused where `pr` is to merge at `head` with no review, as a version that was tried there, and [`Judge::unfit`] finds a
    /// fact that fails: that is written down, so its reviews are asked from then on. Any other request passes.
    pub fn version_stands(
        &mut self,
        github: &impl GitHub,
        pr: &PullRequestRef,
        head: &Sha,
    ) -> Result<(), CompanyError> {
        let listing = self.store.as_ref().tasks()?;
        let task = listing.task_of(&pr.into());
        let Some(moves) = task.and_then(|task| task.version_tried(pr, Some(head))) else {
            return Ok(());
        };
        let Some(fact) = self.unfit(github, moves)? else {
            return Ok(());
        };
        let failed = VersionTried {
            url: pr.clone().into(),
            head: head.clone(),
            moves: moves.clone(),
            fails: Some(fact.clone()),
        };
        self.says_of(pr, &failed)?;
        Err(Refusal::new(format!("{pr} needs its reviews: {fact}")).into())
    }

    /// Has `pr`, which a task links, need no review at the head that `tried` names. Refused, with the reason, where the settings
    /// ask for its reviews or a fact fails. Said before, nothing is written.
    pub fn takes_version(
        &mut self,
        github: &impl GitHub,
        pr: &PullRequestRef,
        tried: &VersionTried,
    ) -> Result<(), CompanyError> {
        if !self.config.approvals.merge.takes_tried_versions(&pr.repo) {
            return Err(Refusal::new(format!(
                "`unreviewed_versions` of [gate.merge] does not name {}",
                pr.repo
            ))
            .into());
        }
        if let Some(fact) = self.unfit(github, &tried.moves)? {
            return Err(Refusal::new(fact).into());
        }
        self.says_of(pr, tried)
    }

    /// Writes `tried` down in the task that links `pr`, where that does not stand there yet.
    fn says_of(
        &mut self,
        pr: &PullRequestRef,
        tried: &VersionTried,
    ) -> Result<(), CompanyError> {
        let store = self.store;
        store.write(|write| {
            let listing = write.tasks()?;
            let task = self.linking(&listing, pr)?;
            let moves = tried.fails.is_none().then_some(&tried.moves);
            if task.version_tried(pr, Some(&tried.head)) != moves {
                self.append(write, &task.id, tried.clone().into(), None)?;
            }
            Ok(())
        })
    }
}
