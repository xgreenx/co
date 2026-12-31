//! The answers a carry gave, each under the commits that decide it, so that the same question is asked once.

use std::{
    collections::HashMap,
    convert::Infallible,
    time::Duration,
};

use co_core::{
    PullRequestRef,
    Sha,
    Verdict,
};
use thiserror::Error;

use super::{
    Carries,
    NoCarry,
    Step,
};
use crate::github::pull_request::Tips;

/// What a carry was asked and answered in one look. It answers the same again and reads nothing.
#[derive(Clone, Debug, Default)]
pub struct Carried {
    heads: HashMap<(PullRequestRef, Sha), Option<Vec<Sha>>>,
    counts: HashMap<(PullRequestRef, Question), Option<bool>>,
    /// What each request changes otherwise since a verdict, by the question whether it counts.
    steps: HashMap<(PullRequestRef, Question), Option<Option<Step>>>,
}

/// A yes or no a carry gives on a verdict, by the commits that decide it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Question {
    /// Whether a verdict given at `given` on `base` counts at `at`.
    Kept {
        at: Sha,
        given: Option<Sha>,
        base: Option<Sha>,
    },
    /// Whether the base branch holds `base`; whether the verdict names its commit counts too.
    OnBase { named: bool, base: Option<Sha> },
    /// Whether `after` holds `before`, both bases of verdicts; whether the later one names its commit counts too.
    ReadsOn {
        named: bool,
        before: Option<Sha>,
        after: Option<Sha>,
    },
}

impl Question {
    fn kept(at: &Sha, verdict: &Verdict) -> Question {
        Question::Kept {
            at: at.clone(),
            given: verdict.sha.clone(),
            base: verdict.base_sha.clone(),
        }
    }

    fn on_base(verdict: &Verdict) -> Question {
        Question::OnBase {
            named: verdict.sha.is_some(),
            base: verdict.base_sha.clone(),
        }
    }

    fn reads_on(before: &Verdict, after: &Verdict) -> Question {
        Question::ReadsOn {
            named: after.sha.is_some(),
            before: before.base_sha.clone(),
            after: after.base_sha.clone(),
        }
    }
}

/// No look has told it, or GitHub did not answer the last one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
#[error("GitHub did not tell it yet")]
pub struct Untold;

impl Carried {
    /// The requests a question of which GitHub did not answer.
    pub fn untold(&self) -> impl Iterator<Item = &PullRequestRef> {
        let heads = self
            .heads
            .iter()
            .filter(|(_, told)| told.is_none())
            .map(|((pr, _), _)| pr);
        let counts = self
            .counts
            .iter()
            .filter(|(_, told)| told.is_none())
            .map(|((pr, _), _)| pr);
        let steps = self
            .steps
            .iter()
            .filter(|(_, told)| told.is_none())
            .map(|((pr, _), _)| pr);
        heads.chain(counts).chain(steps)
    }

    /// Drops what it holds of each request that is not to `keep`.
    pub fn keep(&mut self, keep: impl Fn(&PullRequestRef) -> bool) {
        self.heads.retain(|(pr, _), _| keep(pr));
        self.counts.retain(|(pr, _), _| keep(pr));
        self.steps.retain(|(pr, _), _| keep(pr));
    }

    fn counts(&self, pr: &PullRequestRef, question: Question) -> Result<bool, Untold> {
        self.counts
            .get(&(pr.clone(), question))
            .copied()
            .flatten()
            .ok_or(Untold)
    }
}

impl AsRef<Carried> for Carried {
    fn as_ref(&self) -> &Carried {
        self
    }
}

impl Carries for &Carried {
    type Error = Untold;

    fn heads(&mut self, pr: &PullRequestRef, sha: &Sha) -> Result<Vec<Sha>, Untold> {
        let told = self.heads.get(&(pr.clone(), sha.clone()));
        told.cloned().flatten().ok_or(Untold)
    }

    fn kept(
        &mut self,
        pr: &PullRequestRef,
        sha: &Sha,
        verdict: &Verdict,
    ) -> Result<bool, Untold> {
        self.counts(pr, Question::kept(sha, verdict))
    }

    fn step(
        &mut self,
        pr: &PullRequestRef,
        sha: &Sha,
        verdict: &Verdict,
    ) -> Result<Option<Step>, Untold> {
        let told = self.steps.get(&(pr.clone(), Question::kept(sha, verdict)));
        told.cloned().flatten().ok_or(Untold)
    }

    fn on_base(
        &mut self,
        pr: &PullRequestRef,
        verdict: &Verdict,
    ) -> Result<bool, Untold> {
        self.counts(pr, Question::on_base(verdict))
    }

    fn reads_on(
        &mut self,
        pr: &PullRequestRef,
        before: &Verdict,
        after: &Verdict,
    ) -> Result<bool, Untold> {
        self.counts(pr, Question::reads_on(before, after))
    }

    /// Every answer is held.
    fn hold(&mut self, _held: bool) {}

    /// It asks GitHub nothing.
    fn expect(&mut self, _prs: &[&PullRequestRef]) {}

    /// It compares nothing.
    fn told(&mut self, _pr: &PullRequestRef, _tips: &Tips, _age: Duration) {}
}

/// What a [`Carried`] answers for a reader that asks GitHub nothing: a verdict that GitHub did not tell of counts at its
/// own commit alone, as [`NoCarry`] has it.
#[derive(Clone, Copy, Debug)]
pub struct AsTold<'c>(pub &'c Carried);

impl Carries for AsTold<'_> {
    type Error = Infallible;

    fn heads(&mut self, pr: &PullRequestRef, sha: &Sha) -> Result<Vec<Sha>, Infallible> {
        self.0
            .heads(pr, sha)
            .or_else(|Untold| NoCarry.heads(pr, sha))
    }

    fn kept(
        &mut self,
        pr: &PullRequestRef,
        sha: &Sha,
        verdict: &Verdict,
    ) -> Result<bool, Infallible> {
        let told = self.0.kept(pr, sha, verdict);
        told.or_else(|Untold| NoCarry.kept(pr, sha, verdict))
    }

    fn step(
        &mut self,
        pr: &PullRequestRef,
        sha: &Sha,
        verdict: &Verdict,
    ) -> Result<Option<Step>, Infallible> {
        let told = self.0.step(pr, sha, verdict);
        told.or_else(|Untold| NoCarry.step(pr, sha, verdict))
    }

    fn on_base(
        &mut self,
        pr: &PullRequestRef,
        verdict: &Verdict,
    ) -> Result<bool, Infallible> {
        let told = self.0.on_base(pr, verdict);
        told.or_else(|Untold| NoCarry.on_base(pr, verdict))
    }

    fn reads_on(
        &mut self,
        pr: &PullRequestRef,
        before: &Verdict,
        after: &Verdict,
    ) -> Result<bool, Infallible> {
        let told = self.0.reads_on(pr, before, after);
        told.or_else(|Untold| NoCarry.reads_on(pr, before, after))
    }

    /// Every answer is held.
    fn hold(&mut self, _held: bool) {}

    /// It asks GitHub nothing.
    fn expect(&mut self, _prs: &[&PullRequestRef]) {}

    /// It compares nothing.
    fn told(&mut self, _pr: &PullRequestRef, _tips: &Tips, _age: Duration) {}
}

/// A carry that keeps each answer it passes on; a failed one as untold.
pub struct Recorder<'c, C: ?Sized> {
    /// What is asked.
    pub carry: &'c mut C,
    /// What it answered.
    pub carried: Carried,
}

impl<C: Carries + ?Sized> Recorder<'_, C> {
    fn count(
        &mut self,
        pr: &PullRequestRef,
        question: Question,
        answer: impl FnOnce(&mut C) -> Result<bool, C::Error>,
    ) -> Result<bool, C::Error> {
        let answer = answer(self.carry);
        let kept = answer.as_ref().ok().copied();
        self.carried.counts.insert((pr.clone(), question), kept);
        answer
    }
}

impl<C: Carries + ?Sized> Carries for Recorder<'_, C> {
    type Error = C::Error;

    fn heads(&mut self, pr: &PullRequestRef, sha: &Sha) -> Result<Vec<Sha>, C::Error> {
        let answer = self.carry.heads(pr, sha);
        let kept = answer.as_ref().ok().cloned();
        self.carried.heads.insert((pr.clone(), sha.clone()), kept);
        answer
    }

    fn kept(
        &mut self,
        pr: &PullRequestRef,
        sha: &Sha,
        verdict: &Verdict,
    ) -> Result<bool, C::Error> {
        self.count(pr, Question::kept(sha, verdict), |carry| {
            carry.kept(pr, sha, verdict)
        })
    }

    fn step(
        &mut self,
        pr: &PullRequestRef,
        sha: &Sha,
        verdict: &Verdict,
    ) -> Result<Option<Step>, C::Error> {
        let answer = self.carry.step(pr, sha, verdict);
        let kept = answer.as_ref().ok().cloned();
        self.carried
            .steps
            .insert((pr.clone(), Question::kept(sha, verdict)), kept);
        answer
    }

    fn on_base(
        &mut self,
        pr: &PullRequestRef,
        verdict: &Verdict,
    ) -> Result<bool, C::Error> {
        self.count(pr, Question::on_base(verdict), |carry| {
            carry.on_base(pr, verdict)
        })
    }

    fn reads_on(
        &mut self,
        pr: &PullRequestRef,
        before: &Verdict,
        after: &Verdict,
    ) -> Result<bool, C::Error> {
        self.count(pr, Question::reads_on(before, after), |carry| {
            carry.reads_on(pr, before, after)
        })
    }

    fn hold(&mut self, held: bool) {
        self.carry.hold(held);
    }

    fn expect(&mut self, prs: &[&PullRequestRef]) {
        self.carry.expect(prs);
    }

    fn told(&mut self, pr: &PullRequestRef, tips: &Tips, age: Duration) {
        self.carry.told(pr, tips, age);
    }
}
