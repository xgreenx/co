//! The carry of a merge of main, as GitHub's comparison of the two heads answers it.

use std::{
    convert::Infallible,
    time::Duration,
};

use co_core::{
    PullRequestRef,
    Sha,
    Verdict,
};
use co_github::{
    Carried,
    Carries,
    NoCarry,
    Recorder,
    Tips,
};

/// The head `merged` of `pr` carries the head `reviewed`; all else is as [`NoCarry`] has it.
pub struct MainMerge {
    /// The request whose branch merged main.
    pub pr: PullRequestRef,
    /// The merge.
    pub merged: Sha,
    /// The head it was made on.
    pub reviewed: Sha,
}

impl MainMerge {
    /// What a look that asked for the heads of the merge recorded.
    pub fn recorded(mut self) -> Carried {
        let (pr, merged) = (self.pr.clone(), self.merged.clone());
        let mut look = Recorder {
            carry: &mut self,
            carried: Carried::default(),
        };
        let Ok(_) = look.heads(&pr, &merged);
        look.carried
    }
}

impl Carries for MainMerge {
    type Error = Infallible;

    fn heads(&mut self, pr: &PullRequestRef, sha: &Sha) -> Result<Vec<Sha>, Infallible> {
        let carried = *pr == self.pr && *sha == self.merged;
        Ok(carried.then(|| self.reviewed.clone()).into_iter().collect())
    }

    fn kept(
        &mut self,
        pr: &PullRequestRef,
        sha: &Sha,
        verdict: &Verdict,
    ) -> Result<bool, Infallible> {
        NoCarry.kept(pr, sha, verdict)
    }

    fn on_base(
        &mut self,
        pr: &PullRequestRef,
        verdict: &Verdict,
    ) -> Result<bool, Infallible> {
        NoCarry.on_base(pr, verdict)
    }

    fn reads_on(
        &mut self,
        pr: &PullRequestRef,
        before: &Verdict,
        after: &Verdict,
    ) -> Result<bool, Infallible> {
        NoCarry.reads_on(pr, before, after)
    }

    fn hold(&mut self, _held: bool) {}

    fn expect(&mut self, _prs: &[&PullRequestRef]) {}

    fn told(&mut self, _pr: &PullRequestRef, _tips: &Tips, _age: Duration) {}
}
