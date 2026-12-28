//! The carry a write renders `status.md` with.

use std::time::Duration;

use co_core::{
    Body,
    PullRequestRef,
    Sha,
    Verdict,
};
use co_github::{
    Step,
    Tips,
};

use super::{
    Carries,
    Task,
};

/// The carry a write's `status.md` renders with: the writer's for the PR its event judges and none for every other PR,
/// so a write to a task with many open PRs asks GitHub about one of them at most.
pub(crate) struct Judged<'c, C: Carries + ?Sized> {
    pr: Option<&'c PullRequestRef>,
    carry: &'c mut C,
}

impl<'c, C: Carries + ?Sized> Judged<'c, C> {
    /// `carry` for the PR `body` of `task` judges, a verdict's subject; for any other event, for no PR.
    pub(crate) fn of(task: &'c Task, body: &'c Body, carry: &'c mut C) -> Judged<'c, C> {
        let pr = match body {
            Body::Verdict(verdict) => task.request_of(&verdict.subject),
            _ => None,
        };
        Judged { pr, carry }
    }

    fn judges(&self, pr: &PullRequestRef) -> bool {
        self.pr == Some(pr)
    }
}

impl<C: Carries + ?Sized> Carries for Judged<'_, C> {
    type Error = C::Error;

    fn heads(&mut self, pr: &PullRequestRef, sha: &Sha) -> Result<Vec<Sha>, C::Error> {
        if self.judges(pr) {
            self.carry.heads(pr, sha)
        } else {
            Ok(Vec::new())
        }
    }

    fn kept(
        &mut self,
        pr: &PullRequestRef,
        sha: &Sha,
        verdict: &Verdict,
    ) -> Result<bool, C::Error> {
        if self.judges(pr) {
            self.carry.kept(pr, sha, verdict)
        } else {
            Ok(false)
        }
    }

    fn step(
        &mut self,
        pr: &PullRequestRef,
        sha: &Sha,
        verdict: &Verdict,
    ) -> Result<Option<Step>, C::Error> {
        if self.judges(pr) {
            self.carry.step(pr, sha, verdict)
        } else {
            Ok(None)
        }
    }

    /// Another PR's verdicts are shown at their own commits as they stand.
    fn on_base(
        &mut self,
        pr: &PullRequestRef,
        verdict: &Verdict,
    ) -> Result<bool, C::Error> {
        if self.judges(pr) {
            self.carry.on_base(pr, verdict)
        } else {
            Ok(true)
        }
    }

    fn reads_on(
        &mut self,
        pr: &PullRequestRef,
        before: &Verdict,
        after: &Verdict,
    ) -> Result<bool, C::Error> {
        if self.judges(pr) {
            self.carry.reads_on(pr, before, after)
        } else {
            Ok(true)
        }
    }

    fn hold(&mut self, held: bool) {
        self.carry.hold(held);
    }

    /// It asks about one PR at most.
    fn expect(&mut self, _prs: &[&PullRequestRef]) {}

    fn told(&mut self, pr: &PullRequestRef, tips: &Tips, age: Duration) {
        self.carry.told(pr, tips, age);
    }
}
