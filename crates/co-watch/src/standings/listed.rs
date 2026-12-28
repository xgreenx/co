//! The open requests that GitHub lists in each repository that the settings name, for those that no open task links.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    time::Duration,
};

use co_core::{
    PullRequestRef,
    Repo,
};
use co_github::{
    GitHub,
    OpenPull,
};
use jiff::Timestamp;

use crate::callersindex::{
    ReviewBase,
    UnderReview,
};

use super::{
    MovedRepos,
    PERIOD,
};

/// What GitHub listed of each repository; none before each was asked for once.
#[derive(Clone, Debug, Default)]
pub(crate) struct Listed(Option<BTreeMap<Repo, OfRepo>>);

/// The open requests of one repository, the hundred that changed last.
#[derive(Clone, Debug, Default)]
struct OfRepo {
    /// When GitHub was asked for them; none where that is to be done again.
    asked: Option<Timestamp>,
    /// Whether it did not answer then, so that what it told before stands here.
    failed: bool,
    open: Vec<UnderReview>,
}

impl UnderReview {
    /// One that GitHub's list alone tells of, which does not say who opened it; none for one without a commit.
    fn listed(pull: OpenPull) -> Option<UnderReview> {
        Some(UnderReview {
            name: pull.pr.into(),
            head: pull.commits.last()?.clone(),
            base: ReviewBase::Branch(pull.base),
            ours: false,
            draft: pull.draft,
            pushed: None,
        })
    }
}

impl Listed {
    /// Whether each repository was asked for once.
    pub(crate) fn is_known(&self) -> bool {
        self.0.is_some()
    }

    /// Those of each repository, by it.
    pub(crate) fn all(&self) -> impl Iterator<Item = (&Repo, &UnderReview)> {
        let repos = self.0.iter().flatten();
        repos.flat_map(|(repo, of)| of.open.iter().map(move |one| (repo, one)))
    }

    /// Those of `repo`.
    pub(crate) fn of(&self, repo: &Repo) -> &[UnderReview] {
        let of = self.0.as_ref().and_then(|repos| repos.get(repo));
        of.map_or(&[], |of| &of.open)
    }

    /// Has a repository asked for again in which a request came or went by what `moved`, or one changed that is not among
    /// the `linked`, or that was among them `before`.
    pub(crate) fn moves<'p>(
        &mut self,
        moved: &'p MovedRepos,
        linked: &BTreeSet<PullRequestRef>,
        before: impl Iterator<Item = &'p PullRequestRef>,
    ) {
        let unlinked = moved.changed.iter().chain(before);
        let mut stale: BTreeSet<&Repo> = unlinked
            .filter(|pr| !linked.contains(*pr))
            .map(|pr| &pr.repo)
            .collect();
        stale.extend(&moved.any);
        for (repo, of) in self.0.iter_mut().flatten() {
            if stale.contains(repo) {
                of.asked = None;
            }
        }
    }

    /// Asks `github` at `now` for each of `repos` whose list does not stand, by `follows` as [`super::Outside::follows`]
    /// has it, and gives whether that told anything new. What it told before stays where it does not answer, and is asked
    /// for again after [`PERIOD`] or a change.
    pub(crate) fn ask(
        &mut self,
        github: &dyn GitHub,
        repos: BTreeSet<Repo>,
        follows: impl Fn(&Repo, Duration) -> bool,
        now: Timestamp,
    ) -> bool {
        let is_first = self.0.is_none();
        let mut kept = self.0.take().unwrap_or_default();
        let had = kept.len();
        kept.retain(|repo, _| repos.contains(repo));
        let mut is_new = is_first || kept.len() < had;
        for repo in repos {
            let of = kept.entry(repo.clone()).or_default();
            let stands = of.asked.is_some_and(|asked| {
                let age = now.duration_since(asked).unsigned_abs();
                age < PERIOD || !of.failed && follows(&repo, age)
            });
            if stands {
                continue;
            }
            match github.open_pulls(&repo) {
                Ok(pulls) => {
                    let mut open: Vec<UnderReview> =
                        pulls.into_iter().filter_map(UnderReview::listed).collect();
                    open.sort_by(|one, other| one.name.cmp(&other.name));
                    is_new |= open != of.open;
                    *of = OfRepo {
                        asked: Some(now),
                        failed: false,
                        open,
                    };
                }
                Err(error) => {
                    of.asked = Some(now);
                    of.failed = true;
                    tracing::warn!(%error, %repo, "co_watch::standings: GitHub did not list its open requests");
                }
            }
        }
        self.0 = Some(kept);
        is_new
    }
}
