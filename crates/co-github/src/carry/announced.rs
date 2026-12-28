//! What GitHub's events tell of what a carry reads: the base of a PR, and the branches that moved.

use std::{
    collections::HashMap,
    mem,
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

/// The accounts whose every repository one App tells of, by one webhook: an event of any of them shows that those of all
/// come here.
#[derive(Clone, Debug, Default)]
pub struct Hooks(Vec<String>);

/// The webhook that tells of a repository.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Hook {
    /// The App's.
    App,
    /// One that is known by this repository's events alone.
    Of(Repo),
}

impl Hooks {
    /// Those of an App that is installed on each repository of `accounts`.
    pub fn of<'a>(accounts: impl IntoIterator<Item = &'a String>) -> Hooks {
        Hooks(accounts.into_iter().cloned().collect())
    }

    /// The one that tells of `repo`.
    pub fn telling_of(&self, repo: &Repo) -> Hook {
        match self.0.iter().any(|account| repo.is_of(account)) {
            true => Hook::App,
            false => Hook::Of(repo.clone()),
        }
    }
}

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
    hooks: Hooks,
    /// The first event by each webhook: no change that it tells of stays unheard from then on.
    since: HashMap<Hook, Duration>,
    /// The last event of each PR, with the base it named.
    bases: HashMap<PullRequestRef, (Duration, Option<Base>)>,
    /// The last push to each branch.
    pushes: HashMap<(Repo, String), Duration>,
}

impl Announced {
    /// Nothing told yet by `hooks`.
    pub(crate) fn by(hooks: Hooks) -> Announced {
        Announced {
            hooks,
            ..Announced::default()
        }
    }

    /// Forgets what the events told, and that any came.
    pub(crate) fn forget(&mut self) {
        *self = Announced::by(mem::take(&mut self.hooks));
    }

    /// Takes in `news` of `repo`, which came at `at`.
    pub(crate) fn hear(&mut self, repo: &Repo, news: News<'_>, at: Duration) {
        // An answer older than that stands no more, so nothing is left for them to move.
        let counts = |then: Duration| at.saturating_sub(then) < STANDS;
        self.bases.retain(|_, (then, _)| counts(*then));
        self.pushes.retain(|_, then| counts(*then));
        self.since.entry(self.hooks.telling_of(repo)).or_insert(at);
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
            && self
                .since
                .get(&self.hooks.telling_of(repo))
                .is_some_and(|since| *since <= asked)
    }

    /// Whether `branch` of `repo`, read at `asked`, stands there at `now`: no push moved it, and an event would have told.
    pub(crate) fn stands(
        &self,
        repo: &Repo,
        branch: &str,
        asked: Duration,
        now: Duration,
    ) -> bool {
        self.follows(repo, asked, now) && !self.pushed(repo, branch, asked)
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
