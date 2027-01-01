//! Which commits of the company's main came by a merge of its own. Each is the commit by which a pull request merged into
//! main, as GitHub names it, at a head whose checks passed and which has the reviews that its merge asks for. Who
//! merged it says nothing: the company's merges carry the owner's login too.

use std::{
    collections::BTreeMap,
    sync::Arc,
};

use co_core::{
    PullRequestRef,
    Refusal,
    Repo,
    Sha,
    company::MAIN,
};
use co_github::{
    Answers,
    Ci,
    GitHub,
    RequiredChecks,
    Settlement,
};

use crate::followmain::Comes;

/// Who knows which reviews a pull request has.
pub trait Reviewed: Send + 'static {
    /// What `pr` lacks at `head` of the reviews that its merge asks for, in words; none where it lacks none.
    fn lacks(&self, pr: &PullRequestRef, head: &Sha) -> Result<Option<String>, Refusal>;
}

/// The merges into main of the company's repository.
pub struct OwnMerges<G, R> {
    /// That repository.
    pub repo: Repo,
    /// Where it is asked how a commit came.
    pub github: Arc<G>,
    /// The reviews.
    pub reviewed: R,
}

/// What GitHub tells of the pull requests that brought commits.
struct Told {
    /// By commit, the pull request that brought it.
    brought: BTreeMap<Sha, Option<PullRequestRef>>,
    checks: BTreeMap<PullRequestRef, Ci>,
    settled: BTreeMap<PullRequestRef, Settlement>,
}

impl<G: GitHub, R: Reviewed> OwnMerges<G, R> {
    /// The commits of `commits`, main's newest first, that came otherwise, a line each with why.
    fn others(&self, commits: &[Sha]) -> Result<Vec<String>, Refusal> {
        let Some(newest) = commits.first() else {
            return Ok(Vec::new());
        };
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
        let landed = self
            .github
            .merged(&self.repo, newest.as_str(), None)
            .map_err(Refusal::of)?;
        let of_these = landed
            .into_iter()
            .filter(|landed| commits.contains(&landed.commit));
        let brought: BTreeMap<Sha, Option<PullRequestRef>> =
            of_these.map(|landed| (landed.commit, landed.pr)).collect();
        let prs: Vec<PullRequestRef> = brought.values().flatten().cloned().collect();
        let (checks, settled) = match prs.is_empty() {
            true => Default::default(),
            false => (
                self.github
                    .checks(&prs)
                    .and_then(Answers::whole)
                    .map_err(Refusal::of)?,
                self.github
                    .settlements(&prs)
                    .and_then(Answers::whole)
                    .map_err(Refusal::of)?,
            ),
        };
        Ok(Told {
            brought,
            checks,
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
        let (Some(ci), Some(settled)) = (told.checks.get(pr), told.settled.get(pr))
        else {
            return Ok(Some(format!("GitHub does not tell how {pr} merged")));
        };
        if ci.base != MAIN || settled.commit.as_ref() != Some(commit) {
            return Ok(Some(format!(
                "it is not the commit by which {pr} merged into {MAIN}"
            )));
        }
        let head = &settled.head;
        if ci.head != *head {
            return Ok(Some(format!(
                "{pr} merged at {head}, and GitHub tells the checks of {}",
                ci.head
            )));
        }
        match ci.required_checks() {
            RequiredChecks::Passed => {}
            // A head that runs no check, where the branch requires none.
            RequiredChecks::Absent(required) if required.is_empty() => {}
            other => {
                return Ok(Some(format!("{pr} merged at {head} with checks {other}")))
            }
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
                Some(
                    "- How they came was not read to the end; the daemon's log says why."
                        .to_owned(),
                )
            }
        }
    }
}
