//! What an act of the owner's page is checked against: a branch's and a tag's commit, a run and the environments it
//! waits for, and a release's draft. All on the login `gh` itself holds, whose rights the answers tell.

use co_core::{Repo, RunRef, Sha};
use serde::Deserialize;

use crate::github::Result;
use crate::github::actions::ActionsRun;
use crate::github::api::{Api, quoted_path};
use crate::github::error::GitHubError;
use crate::github::gh::Gh;
use crate::github::process::Run as _;
use crate::github::rest::{CommitName, Run};

/// An environment a run waits for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Waiting {
    /// GitHub's number of it.
    pub id: u64,
    /// Its name.
    pub name: String,
    /// Whether this login may approve it.
    pub approvable: bool,
}

/// A release.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Release {
    /// The tag it has, or gets.
    #[serde(rename = "tag_name")]
    pub tag: String,
    /// Where GitHub makes the tag while there is none: a branch or a commit.
    #[serde(rename = "target_commitish")]
    pub target: String,
    /// Its title.
    pub name: Option<String>,
    /// What it says of itself.
    #[serde(rename = "body")]
    pub text: Option<String>,
    /// Whether it is not published yet.
    pub draft: bool,
    /// Whether it is marked as not ready for production.
    pub prerelease: bool,
    /// Its files.
    pub assets: Vec<Asset>,
}

/// A file of a release.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Asset {
    /// Its name.
    pub name: String,
    /// GitHub's digest of it; none for a file from before GitHub made them.
    pub digest: Option<String>,
}

/// An environment a run waits for, as GitHub tells it.
#[derive(Deserialize)]
struct Pending {
    environment: Environment,
    current_user_can_approve: bool,
}

/// Where a commit stands to a branch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Placed {
    /// It is the branch's last.
    Last,
    /// The branch holds it, and has moved on to this one.
    Behind(Sha),
    /// The branch doesn't hold it, or there is no such branch.
    Elsewhere,
}

/// The commit that two others share.
#[derive(Deserialize)]
struct Shared {
    merge_base_commit: CommitName,
}

/// An environment by its number and name.
#[derive(Deserialize)]
struct Environment {
    id: u64,
    name: String,
}

impl Api {
    /// GitHub's answer at `route`, on the login `gh` itself holds.
    fn seen<T: for<'de> Deserialize<'de>>(&self, route: &str) -> Result<T> {
        let out = self
            .tool
            .command(&["api", route])
            .env(self.tool.env.clone().without_tokens())
            .answer(&self.tool.process)?;
        Self::read(route, &out)
    }
}

impl Gh {
    /// The commit `branch` ends at; none while there is no such branch.
    pub fn branch_head(&self, repo: &Repo, branch: &str) -> Result<Option<Sha>> {
        self.ref_head(repo, "heads", branch)
    }

    /// Where `commit` stands to `branch`.
    pub fn placed(&self, repo: &Repo, branch: &str, commit: &Sha) -> Result<Placed> {
        let last = match self.branch_head(repo, branch)? {
            None => return Ok(Placed::Elsewhere),
            Some(last) if last == *commit => return Ok(Placed::Last),
            Some(last) => last,
        };
        let shared: Shared = self.api.seen(&format!("repos/{repo}/compare/{commit}...{last}"))?;
        Ok(match shared.merge_base_commit.sha == *commit {
            true => Placed::Behind(last),
            false => Placed::Elsewhere,
        })
    }

    /// The commit `tag` names; none while there is no such tag.
    pub fn tag_head(&self, repo: &Repo, tag: &str) -> Result<Option<Sha>> {
        self.ref_head(repo, "tags", tag)
    }

    /// The commit the ref `name` of `kind` stands at; none while there is no such ref.
    fn ref_head(&self, repo: &Repo, kind: &str, name: &str) -> Result<Option<Sha>> {
        let route = format!("repos/{repo}/commits/{kind}/{}", quoted_path(name));
        match self.api.seen::<CommitName>(&route) {
            Ok(commit) => Ok(Some(commit.sha)),
            Err(error @ GitHubError::Failed { .. }) if error.answered() => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// A run at its latest attempt.
    pub fn run(&self, run: &RunRef) -> Result<ActionsRun> {
        let route = format!("repos/{}/actions/runs/{}", run.repo, run.id);
        Ok(self.api.seen::<Run>(&route)?.into())
    }

    /// The environments whose approval a run waits for.
    pub fn waits(&self, run: &RunRef) -> Result<Vec<Waiting>> {
        let route = format!("repos/{}/actions/runs/{}/pending_deployments", run.repo, run.id);
        let pending: Vec<Pending> = self.api.seen(&route)?;
        let waiting = pending.into_iter().map(|pending| Waiting {
            id: pending.environment.id,
            name: pending.environment.name,
            approvable: pending.current_user_can_approve,
        });
        Ok(waiting.collect())
    }

    /// A release, a draft too.
    pub fn release(&self, repo: &Repo, id: u64) -> Result<Release> {
        self.api.seen(&format!("repos/{repo}/releases/{id}"))
    }
}
