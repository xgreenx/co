//! The carry a write renders `status.md` with.

use co_core::{Body, Verdict};

use super::Carries;

/// The carry a write's `status.md` renders with: the writer's for the PR its event judges and none for every other PR,
/// so a write to a task with many open PRs asks GitHub about one of them at most.
pub(crate) struct Judged<'c, C: Carries + ?Sized> {
    url: Option<&'c str>,
    carry: &'c mut C,
}

impl<'c, C: Carries + ?Sized> Judged<'c, C> {
    /// `carry` for the PR `body` judges, a verdict's subject; for any other event, for no PR.
    pub(crate) fn of(body: &'c Body, carry: &'c mut C) -> Judged<'c, C> {
        let url = match body {
            Body::Verdict(verdict) => Some(verdict.subject.as_str()),
            _ => None,
        };
        Judged { url, carry }
    }

    fn judges(&self, url: &str) -> bool {
        self.url == Some(url)
    }
}

impl<C: Carries + ?Sized> Carries for Judged<'_, C> {
    type Error = C::Error;

    fn heads(&mut self, url: &str, sha: &str) -> Result<Vec<String>, C::Error> {
        if self.judges(url) {
            self.carry.heads(url, sha)
        } else {
            Ok(Vec::new())
        }
    }

    fn kept(&mut self, url: &str, sha: &str, verdict: &Verdict) -> Result<bool, C::Error> {
        if self.judges(url) {
            self.carry.kept(url, sha, verdict)
        } else {
            Ok(false)
        }
    }

    /// Another PR's verdicts are shown at their own commits as they stand.
    fn on_base(&mut self, url: &str, verdict: &Verdict) -> Result<bool, C::Error> {
        if self.judges(url) {
            self.carry.on_base(url, verdict)
        } else {
            Ok(true)
        }
    }

    fn reads_on(&mut self, url: &str, before: &Verdict, after: &Verdict) -> Result<bool, C::Error> {
        if self.judges(url) {
            self.carry.reads_on(url, before, after)
        } else {
            Ok(true)
        }
    }

    fn hold(&mut self, held: bool) {
        self.carry.hold(held);
    }

    /// It asks about one PR at most.
    fn expect(&mut self, _urls: &[&str]) {}
}
