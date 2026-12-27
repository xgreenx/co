//! What GitHub's events tell of what a carry reads: the base of a PR, and the branches that moved.

use std::{
    collections::HashMap,
    time::Duration,
};

use co_core::{
    PullRequestRef,
    Repo,
};

use super::FRESH;
use crate::github::pull_request::Base;

/// How long an answer stands that no event moved, where events come: one may be lost.
pub const STANDS: Duration = Duration::from_secs(60 * 60);

/// What an event of a repository tells of its branches.
#[derive(Debug, Clone, Copy)]
pub enum News<'n> {
    /// Something happened to the PR of this number, which merges into this base; none where the event names none.
    PullRequest(u64, Option<&'n Base>),
    /// This branch moved.
    Push(&'n str),
    /// Neither.
    Other,
}

/// What the events told, each by when it came.
#[derive(Default)]
pub(crate) struct Announced {
    /// The first event of each repository: no change of it stays unheard from then on.
    since: HashMap<Repo, Duration>,
    /// The last event of each PR, with the base it named.
    bases: HashMap<PullRequestRef, (Duration, Option<Base>)>,
    /// The last push to each branch.
    pushes: HashMap<(Repo, String), Duration>,
}

impl Announced {
    /// Takes in `news` of `repo`, which came at `at`.
    pub(crate) fn hear(&mut self, repo: &Repo, news: News<'_>, at: Duration) {
        // An answer older than that stands no more, so nothing is left for them to move.
        let counts = |then: Duration| at.saturating_sub(then) < STANDS;
        self.bases.retain(|_, (then, _)| counts(*then));
        self.pushes.retain(|_, then| counts(*then));
        self.since.entry(repo.clone()).or_insert(at);
        match news {
            News::PullRequest(number, base) => {
                let repo = repo.clone();
                self.bases
                    .insert(PullRequestRef { repo, number }, (at, base.cloned()));
            }
            News::Push(branch) => {
                self.pushes.insert((repo.clone(), branch.to_owned()), at);
            }
            News::Other => {}
        }
    }

    /// Whether an answer about `repo`, asked for at `asked`, stands at `now` unless an event moved it.
    pub(crate) fn follows(&self, repo: &Repo, asked: Duration, now: Duration) -> bool {
        now.saturating_sub(asked) < STANDS
            && self.since.get(repo).is_some_and(|since| *since <= asked)
    }

    /// Whether an event of `pr` came at `asked` or later.
    pub(crate) fn moved(&self, pr: &PullRequestRef, asked: Duration) -> bool {
        self.bases.get(pr).is_some_and(|(at, _)| *at >= asked)
    }

    /// Whether the last event of `pr` names another base than `read`: GitHub's answer was older than the event.
    pub(crate) fn contradicts(&self, pr: &PullRequestRef, read: &Base) -> bool {
        let named = self.bases.get(pr).and_then(|(_, base)| base.as_ref());
        named.is_some_and(|base| base != read)
    }

    /// Whether `branch` of `repo` moved at `asked` or later, or so shortly before that GitHub's answer may be older than
    /// the push.
    pub(crate) fn pushed(&self, repo: &Repo, branch: &str, asked: Duration) -> bool {
        let last = self.pushes.get(&(repo.clone(), branch.to_owned()));
        last.is_some_and(|at| asked.saturating_sub(*at) < FRESH)
    }
}
