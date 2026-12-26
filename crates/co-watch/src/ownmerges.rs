//! Which commits of the company's main came by a merge of its own. Each is the commit by which a pull request merged into
//! main, as GitHub names it; and the owner merged that, or a merge line named its head and every review it needs is in there.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use co_core::{PullRequestRef, Refusal, Repo, Sha};
use co_github::{Base, GitHub, Login, Settlement};
use co_messages::messages::room::Room;

use crate::followmain::{Comes, MAIN};

/// Who knows which reviews a pull request has.
pub trait Reviewed: Send + 'static {
    /// What the approves of `pr` at `head` lack for its merge, in words; none where every review it needs is in.
    fn lacks(&self, pr: &PullRequestRef, head: &Sha) -> Result<Option<String>, Refusal>;
}

/// The merges into main of the company's repository.
pub struct OwnMerges<G, R> {
    /// That repository.
    pub repo: Repo,
    /// Where it is asked how a commit came.
    pub github: Arc<G>,
    /// The messages, whose log holds each merge that a merge line named.
    pub room: Arc<Room>,
    /// The reviews.
    pub reviewed: R,
    /// How long a merge may take to stand in that log: the daemon hears of the push and of the merge at about once.
    pub patience: Duration,
}

/// What GitHub tells of the pull requests that brought commits.
struct Told {
    /// By commit, the pull request that brought it.
    brought: BTreeMap<Sha, Option<PullRequestRef>>,
    bases: BTreeMap<PullRequestRef, Base>,
    settled: BTreeMap<PullRequestRef, Settlement>,
}

impl<G: GitHub, R: Reviewed> OwnMerges<G, R> {
    /// The commits of `commits`, main's newest first, that came otherwise, a line each with why.
    fn others(&self, commits: &[Sha]) -> Result<Vec<String>, Refusal> {
        let Some(newest) = commits.first() else {
            return Ok(Vec::new());
        };
        self.room.wait(Instant::now() + self.patience, |mailroom| {
            let logged = commits
                .iter()
                .all(|commit| mailroom.merge_as(commit.as_str()).is_some());
            logged.then_some(())
        });
        let told = self.told(newest, commits)?;
        let mut others = Vec::new();
        for commit in commits {
            if let Some(why) = self.why(commit, &told)? {
                others.push(format!("- {commit}: {why}"));
            }
        }
        Ok(others)
    }

    /// What GitHub tells of `commits`, of which `newest` is the newest.
    fn told(&self, newest: &Sha, commits: &[Sha]) -> Result<Told, Refusal> {
        let landed = self.github.merged(&self.repo, newest, None).map_err(Refusal::of)?;
        let of_these = landed.into_iter().filter(|landed| commits.contains(&landed.commit));
        let brought: BTreeMap<Sha, Option<PullRequestRef>> =
            of_these.map(|landed| (landed.commit, landed.pr)).collect();
        let prs: Vec<PullRequestRef> = brought.values().flatten().cloned().collect();
        let (bases, settled) = match prs.is_empty() {
            true => Default::default(),
            false => (
                self.github.bases(&prs).map_err(Refusal::of)?,
                self.github.settlements(&prs).map_err(Refusal::of)?,
            ),
        };
        Ok(Told {
            brought,
            bases,
            settled,
        })
    }

    /// Why `commit` is no merge of the company's own; none where it is one.
    fn why(&self, commit: &Sha, told: &Told) -> Result<Option<String>, Refusal> {
        let Some(brought) = told.brought.get(commit) else {
            return Ok(Some("GitHub does not tell how it came".to_owned()));
        };
        let Some(pr) = brought else {
            return Ok(Some("no pull request brought it".to_owned()));
        };
        let (Some(base), Some(settled)) = (told.bases.get(pr), told.settled.get(pr)) else {
            return Ok(Some(format!("GitHub does not tell how {pr} merged")));
        };
        if base.branch != MAIN || settled.commit.as_ref() != Some(commit) {
            return Ok(Some(format!("it is not the commit by which {pr} merged into {MAIN}")));
        }
        if Login::from(settled.by.as_str()).is_owner() {
            return Ok(None);
        }
        let head = &settled.head;
        let logged = self.room.read(|mailroom| {
            let merge = mailroom.merge_as(commit.as_str());
            merge.is_some_and(|merge| merge.pr == *pr && merge.head == head.as_str())
        });
        if !logged {
            return Ok(Some(format!("{pr} merged at {head} with no merge line")));
        }
        let lacks = self.reviewed.lacks(pr, head)?;
        Ok(lacks.map(|lacks| format!("{pr} merged at {head} with {lacks}")))
    }
}

impl<G: GitHub + Send + Sync + 'static, R: Reviewed> Comes for OwnMerges<G, R> {
    fn otherwise(&self, commits: &[Sha]) -> Option<String> {
        match self.others(commits) {
            Ok(others) if others.is_empty() => None,
            Ok(others) => Some(others.join("\n")),
            Err(error) => {
                tracing::warn!(%error, "how the new commits of main came is not known");
                Some("- How they came was not read to the end; the daemon's log says why.".to_owned())
            }
        }
    }
}
