//! The open requests that GitHub lists in each repository of a project, and in each other one of ours that somebody works in,
//! for those that no open task links.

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
    OpenHead,
};
use co_ledger::Projects;
use jiff::Timestamp;

use crate::{
    callersindex::{
        ReviewBase,
        UnderReview,
    },
    event::GitHubEvent,
};

use super::{
    MovedRepos,
    PERIOD,
    why::{
        Why,
        Whys,
    },
};

/// What GitHub listed.
#[derive(Clone, Debug, Default)]
pub(crate) struct Listed {
    /// The open requests of each repository; none before each was asked for once.
    open: Option<BTreeMap<Repo, OfRepo>>,
    /// The repositories of each account of which a project names some by a glob.
    owners: BTreeMap<String, OfOwner>,
}

/// The repositories of one account: those that GitHub listed once, and each that an event named since.
#[derive(Clone, Debug, Default)]
struct OfOwner {
    /// When GitHub did not answer; none where it did.
    failed: Option<Timestamp>,
    /// Why it did not since it last did, but for a limit that is used up.
    fault: Option<String>,
    repos: BTreeSet<Repo>,
}

/// The open requests of one repository, the hundred that changed last.
#[derive(Clone, Debug, Default)]
struct OfRepo {
    /// When GitHub was asked for them; none where that is to be done again.
    asked: Option<Timestamp>,
    /// Whether it did not answer then, so that what it told before stands here.
    failed: bool,
    /// Why it did not since it last did, but for a limit that is used up.
    fault: Option<String>,
    open: Vec<UnderReview>,
}

impl UnderReview {
    /// One that GitHub's list alone tells of, which does not say who opened it.
    fn listed(open: OpenHead) -> UnderReview {
        UnderReview {
            name: open.pr.into(),
            head: open.head,
            base: ReviewBase::Branch(open.base),
            ours: false,
            branch: None,
            below: None,
            draft: open.draft,
            pushed: None,
        }
    }
}

impl Listed {
    /// Whether each repository was asked for once.
    pub(crate) fn is_known(&self) -> bool {
        self.open.is_some()
    }

    /// Whether `repo` was asked for.
    pub(crate) fn knows(&self, repo: &Repo) -> bool {
        self.open
            .as_ref()
            .is_some_and(|repos| repos.contains_key(repo))
    }

    /// Those of each repository, by it.
    pub(crate) fn all(&self) -> impl Iterator<Item = (&Repo, &UnderReview)> {
        let repos = self.open.iter().flatten();
        repos.flat_map(|(repo, of)| of.open.iter().map(move |one| (repo, one)))
    }

    /// Those of `repo`.
    pub(crate) fn of(&self, repo: &Repo) -> &[UnderReview] {
        let of = self.open.as_ref().and_then(|repos| repos.get(repo));
        of.map_or(&[], |of| &of.open)
    }

    /// Each account and each repository whose list was asked for, with why GitHub did not give it.
    pub(crate) fn reads(&self) -> impl Iterator<Item = (String, Option<&str>)> {
        let owners = self.owners.iter();
        let owners = owners.map(|(owner, of)| (owner.clone(), of.fault.as_deref()));
        let repos = self.open.iter().flatten();
        owners.chain(repos.map(|(repo, of)| (repo.to_string(), of.fault.as_deref())))
    }

    /// Whether it tells of `pr` as `event` names it.
    pub(crate) fn has(&self, pr: &PullRequestRef, event: &GitHubEvent) -> bool {
        let mut open = self.of(&pr.repo).iter();
        open.any(|one| {
            let is_found = match &one.base {
                ReviewBase::Branch(base) => event.finds_as(&one.head, base, one.draft),
                ReviewBase::Commit(_) => false,
            };
            one.name.pull_request() == Some(pr) && is_found
        })
    }

    /// Those that GitHub did not give.
    fn faulty(&self) -> BTreeSet<String> {
        let faulty = self.reads().filter(|(_, fault)| fault.is_some());
        faulty.map(|(name, _)| name).collect()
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
        for &repo in &stale {
            if let Some(of) = self.owners.get_mut(repo.owner()) {
                of.repos.insert(repo.clone());
            }
        }
        for (repo, of) in self.open.iter_mut().flatten() {
            if stale.contains(repo) {
                of.asked = None;
            }
        }
    }

    /// The repositories of `projects`. `github` is asked at `now` for those of each account that a glob names, once, and again
    /// [`PERIOD`] after it did not answer.
    fn repos(
        &mut self,
        github: &dyn GitHub,
        projects: &Projects,
        now: Timestamp,
    ) -> BTreeSet<Repo> {
        let owners = projects.owners();
        self.owners
            .retain(|owner, _| owners.contains(owner.as_str()));
        for owner in owners {
            let is_over = |at| now.duration_since(at).unsigned_abs() >= PERIOD;
            let kept = self.owners.get(owner);
            if kept.is_some_and(|of| !of.failed.is_some_and(is_over)) {
                continue;
            }
            let of = self.owners.entry(owner.to_owned()).or_default();
            match github.repositories(owner) {
                Ok(repos) => {
                    of.failed = None;
                    of.fault = None;
                    of.repos.extend(repos);
                }
                Err(error) => {
                    of.failed = Some(now);
                    if !error.limited() {
                        of.fault = Some(error.to_string());
                    }
                    tracing::warn!(%error, %owner, "co_watch::standings: GitHub did not list the repositories");
                }
            }
        }
        let is_named = |repo: &&Repo| projects.of_repo(repo).next().is_some();
        let listed = self.owners.values().flat_map(|of| &of.repos);
        let mut repos = projects.named();
        repos.extend(listed.filter(is_named).cloned());
        repos
    }

    /// Asks `github` at `now`, once for all, for each repository of `projects` and of `worked` whose list does not stand, by `follows` as
    /// [`super::Outside::follows`] has it, and gives whether that told anything new, as that a repository has no request, or
    /// that a list reads no more. What it told before stays where it does not answer, and is asked for again after [`PERIOD`]
    /// or a change.
    pub(crate) fn ask(
        &mut self,
        github: &dyn GitHub,
        (projects, worked): (&Projects, BTreeSet<Repo>),
        follows: impl Fn(&Repo, Duration) -> bool,
        now: Timestamp,
    ) -> bool {
        let faulty = self.faulty();
        let mut repos = self.repos(github, projects, now);
        repos.extend(worked);
        let is_first = self.open.is_none();
        let mut kept = self.open.take().unwrap_or_default();
        let had = kept.len();
        kept.retain(|repo, _| repos.contains(repo));
        let mut is_new = is_first || kept.len() < had;
        let mut due = Vec::new();
        let mut whys = Vec::new();
        for repo in repos {
            let unread = !kept.contains_key(&repo);
            is_new |= unread;
            let of = kept.entry(repo.clone()).or_default();
            let stands = of.asked.is_some_and(|asked| {
                let age = now.duration_since(asked).unsigned_abs();
                age < PERIOD || !of.failed && follows(&repo, age)
            });
            if stands {
                continue;
            }
            whys.push(match of.asked {
                None if unread => Why::Unread,
                None => Why::Others,
                Some(_) if of.failed => Why::Owed,
                Some(_) => Why::Lost,
            });
            due.push(repo);
        }
        let told = match due.is_empty() {
            true => BTreeMap::new(),
            false => Whys::from_iter(whys).ask(|| github.open_heads(&due)),
        };
        for (repo, told) in told {
            let of = kept.entry(repo.clone()).or_default();
            match told {
                Ok(heads) => {
                    let mut open: Vec<UnderReview> =
                        heads.into_iter().map(UnderReview::listed).collect();
                    open.sort_by(|one, other| one.name.cmp(&other.name));
                    is_new |= open != of.open;
                    *of = OfRepo {
                        asked: Some(now),
                        failed: false,
                        fault: None,
                        open,
                    };
                }
                Err(error) => {
                    of.asked = Some(now);
                    of.failed = true;
                    if !error.limited() {
                        of.fault = Some(error.to_string());
                    }
                    tracing::warn!(%error, %repo, "co_watch::standings: GitHub did not list its open requests");
                }
            }
        }
        self.open = Some(kept);
        is_new || self.faulty() != faulty
    }
}
