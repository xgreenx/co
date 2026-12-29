//! The requests that will conflict with a ready one once it merges, told to their authors before that.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fmt,
};

use co_core::{
    PullRequestRef,
    Repo,
    Sha,
};
use co_github::{
    GitHubError,
    Merging,
    Mirror,
};
use serde::{
    Deserialize,
    Serialize,
};

use super::{
    Conflict,
    ConflictsTold,
    Request,
};

/// What merging a request with a ready one gave.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Met {
    /// The head of the ready one.
    pub ready: Sha,
    /// The head of the request itself.
    pub own: Sha,
    /// The first files both change otherwise; empty where they merge.
    pub files: Vec<String>,
    /// How many more there are.
    pub more: usize,
    /// Whether the request, once it takes the ready one in, shows its own lines alone on that one's branch: this holds each
    /// commit of the base that the request holds. Never where they merge.
    #[serde(default)]
    pub stands: bool,
}

/// A ready request, and one that merges after it.
type Pair = (PullRequestRef, PullRequestRef);

/// Each request that newly meets ready ones, with those.
pub(crate) type Meetings = BTreeMap<PullRequestRef, BTreeSet<PullRequestRef>>;

impl Request {
    /// Whether it merges into its base as far as it was tried.
    fn merges(&self) -> bool {
        self.clean.is_some() && self.conflict.is_none()
    }

    /// Whether `ready` holds each commit of its base that it holds itself.
    fn stands_on(&self, ready: &Sha, mirror: &Mirror<'_>) -> Result<bool, GitHubError> {
        let Some(tried) = &self.tried else {
            return Ok(false);
        };
        let Some(fork) = mirror.fork(&tried.base, &self.head)? else {
            return Ok(false);
        };
        Ok(mirror.holds(ready, &fork)? == Some(true))
    }
}

impl ConflictsTold {
    /// Tries each request of `repo` with each ready one that goes before it, in `mirror`, but none `aside`: those whose head it
    /// lacks, and those that a block holds. Two heads that were tried are not tried again. Answers the pairs that conflict
    /// and did not before.
    pub(crate) fn meet(
        &mut self,
        repo: &Repo,
        mirror: &Mirror<'_>,
        aside: &BTreeSet<PullRequestRef>,
    ) -> Result<Meetings, GitHubError> {
        let pairs = self.pairs(repo, aside);
        let heads: Vec<(&Sha, &Sha)> = pairs
            .iter()
            .map(|(ready, later)| (&self.0[ready].head, &self.0[later].head))
            .collect();
        let merges = mirror.merges(&heads)?;
        let mut tried = Vec::new();
        for ((pair, (ready, own)), merging) in pairs.into_iter().zip(heads).zip(merges) {
            let later = &self.0[&pair.1];
            let met = merging.map_err(GitHubError::from).and_then(|merging| {
                Ok(match merging {
                    Merging::Clean(_) => (Vec::new(), false),
                    Merging::Conflicts { files, .. } => {
                        (files, later.stands_on(ready, mirror)?)
                    }
                })
            });
            let (files, stands) = match met {
                Ok(met) => met,
                Err(error) => {
                    tracing::warn!(%error, ready = %pair.0, later = %pair.1, "co daemon: two requests were not tried");
                    continue;
                }
            };
            let (files, more) = Conflict::files(&files);
            let met = Met {
                ready: ready.clone(),
                own: own.clone(),
                files,
                more,
                stands,
            };
            tried.push((pair, met));
        }
        let mut found = Meetings::new();
        for ((ready, later), met) in tried {
            let Some(request) = self.0.get_mut(&later) else {
                continue;
            };
            let conflicts = !met.files.is_empty();
            let before = request.meets.insert(ready.clone(), met);
            if conflicts && before.is_none_or(|before| before.files.is_empty()) {
                found.entry(later).or_default().insert(ready);
            }
        }
        Ok(found)
    }

    /// The pairs of `repo` to try: both merge into the same base, and a ready one goes before each draft and before each
    /// ready one of a higher number.
    fn pairs(&self, repo: &Repo, aside: &BTreeSet<PullRequestRef>) -> Vec<Pair> {
        let merging = self.0.iter().filter(|(pr, request)| {
            pr.repo == *repo && !aside.contains(*pr) && request.merges()
        });
        let merging: Vec<(&PullRequestRef, &Request)> = merging.collect();
        let mut pairs = Vec::new();
        for (ready, first) in &merging {
            if first.draft {
                continue;
            }
            for (later, second) in &merging {
                let after = second.draft || later.number > ready.number;
                let known = second
                    .meets
                    .get(*ready)
                    .is_some_and(|met| met.ready == first.head && met.own == second.head);
                if ready != later && after && !known && first.base == second.base {
                    pairs.push(((*ready).clone(), (*later).clone()));
                }
            }
        }
        pairs
    }
}

/// The notice to a request's author of the ready ones that it will conflict with.
pub(crate) struct Ahead<'r> {
    pub(crate) pr: &'r PullRequestRef,
    pub(crate) task: &'r str,
    pub(crate) base: &'r str,
    /// Whether it is a draft, and so merges after those that are ready.
    pub(crate) draft: bool,
    /// The branch of the first ready one, where its author may solve it on top of that: a draft that stands on it, where branches stack. One that is ready too has reviews, which a push would ask for again.
    pub(crate) on_top: Option<&'r str>,
    /// Each ready one with who goes on with it, by name.
    pub(crate) meets: Vec<(&'r PullRequestRef, &'r str, &'r Met)>,
}

impl fmt::Display for Ahead<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Ahead {
            pr,
            task,
            base,
            draft,
            on_top,
            meets,
        } = self;
        write!(
            f,
            "{task}: {pr} conflicts with each of these, which are ready to merge:"
        )?;
        for (ready, author, met) in meets {
            write!(f, "\n- {ready}, {author}'s: {}", met.files.join(", "))?;
            if met.more > 0 {
                write!(f, " and {} more", met.more)?;
            }
        }
        if let (Some(branch), Some((ready, ..))) = (on_top, meets.first()) {
            write!(
                f,
                "\nSolve it now, on top of {ready}: `git fetch origin {branch} && git merge FETCH_HEAD`. Push, then put your \
                 request onto it: `gh pr edit {pr} --base {branch}`. It then shows your own lines alone, and merges after that \
                 one. Once that has merged, `{base}` goes in without the same conflict: where it needs a command, you hear \
                 it. Or leave these lines until then, and take `{base}` in once."
            )
        } else if *draft {
            write!(
                f,
                "\nLeave these lines until it has merged, and take `{base}` in once then."
            )
        } else {
            write!(f, "\nWhichever merges second takes `{base}` in once, then.")
        }
    }
}
