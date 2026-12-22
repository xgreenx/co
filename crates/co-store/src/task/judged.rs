//! The carry a write renders `status.md` with.

use co_core::{Body, Verdict};

use super::Carries;

/// The carry a write's `status.md` renders with: the writer's for the PR its event judges and none for every other PR,
/// so a write to a task with many open PRs asks GitHub about one of them at most.
pub(crate) struct Judged<'c> {
    url: Option<&'c str>,
    carry: &'c mut dyn Carries,
}

impl<'c> Judged<'c> {
    /// `carry` for the PR `body` judges, a verdict's subject; for any other event, for no PR.
    pub(crate) fn of(body: &'c Body, carry: &'c mut dyn Carries) -> Judged<'c> {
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

impl Carries for Judged<'_> {
    fn heads(&mut self, url: &str, sha: &str) -> Vec<String> {
        if self.judges(url) {
            self.carry.heads(url, sha)
        } else {
            Vec::new()
        }
    }

    fn kept(&mut self, url: &str, sha: &str, verdict: &Verdict) -> bool {
        self.judges(url) && self.carry.kept(url, sha, verdict)
    }

    fn hold(&mut self, held: bool) {
        self.carry.hold(held);
    }
}
