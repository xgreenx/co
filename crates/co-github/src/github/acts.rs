//! What the buttons of the owner's page do on GitHub besides a merge: a workflow's start, another attempt of a run, the
//! approval of one that waits, and a release's publication; and the reads each is checked against first.

use std::collections::BTreeMap;

use co_core::{Repo, RunRef, Sha};
use serde::{Deserialize, Serialize};

use crate::github::Result;
use crate::github::actions::ActionsRun;
use crate::github::api::{Api, quoted, quoted_path};
use crate::github::error::GitHubError;
use crate::github::gh::Gh;
use crate::github::process::Run as _;
use crate::github::rest::{CommitName, Run};

/// The acts and their reads, all on one login. An error past an act's deadline leaves open whether it happened.
pub trait Runner {
    /// The commit `branch` ends at.
    fn branch_head(&self, repo: &Repo, branch: &str) -> Result<Sha>;
    /// The commit `tag` names; none while there is no such tag.
    fn tag_head(&self, repo: &Repo, tag: &str) -> Result<Option<Sha>>;
    /// A run at its latest attempt.
    fn run(&self, run: &RunRef) -> Result<ActionsRun>;
    /// The environments whose approval a run waits for.
    fn waits(&self, run: &RunRef) -> Result<Vec<Waiting>>;
    /// A release, a draft too.
    fn release(&self, repo: &Repo, id: u64) -> Result<Release>;
    /// Starts the workflow file `workflow` on `branch` with `inputs`, and gives the run.
    fn start(&self, repo: &Repo, workflow: &str, branch: &str, inputs: &BTreeMap<String, String>) -> Result<RunRef>;
    /// Runs a run's jobs once more, all of them.
    fn rerun(&self, run: &RunRef) -> Result<()>;
    /// Lets a run into the environment GitHub numbers `environment`.
    fn approve(&self, run: &RunRef, environment: u64) -> Result<()>;
    /// Cancels a run.
    fn cancel(&self, run: &RunRef) -> Result<()>;
    /// Publishes the draft `id` as `publication` has it, and gives its page.
    fn publish(&self, repo: &Repo, id: u64, publication: &Publication<'_>) -> Result<String>;
}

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

/// All that a release is published with, so nothing of the draft goes out unread.
#[derive(Clone, Copy, Debug, Serialize)]
pub struct Publication<'a> {
    /// The tag.
    #[serde(rename = "tag_name")]
    pub tag: &'a str,
    /// The commit the tag is made at where there is none yet.
    #[serde(rename = "target_commitish")]
    pub head: &'a Sha,
    /// Whether it is marked as not ready for production. One that is ready becomes the latest.
    pub prerelease: bool,
    /// What it says of itself.
    #[serde(rename = "body")]
    pub text: &'a str,
}

/// The body that publishes a release.
#[derive(Serialize)]
struct Published<'a> {
    #[serde(flatten)]
    publication: &'a Publication<'a>,
    draft: bool,
    make_latest: &'static str,
}

/// The body that starts a workflow.
#[derive(Serialize)]
struct Start<'a> {
    #[serde(rename = "ref")]
    on: String,
    inputs: &'a BTreeMap<String, String>,
}

/// GitHub's answer to a start.
#[derive(Deserialize)]
struct Started {
    workflow_run_id: u64,
}

/// The body that approves an environment.
#[derive(Serialize)]
struct Approved {
    environment_ids: [u64; 1],
    state: &'static str,
    comment: &'static str,
}

/// An environment a run waits for, as GitHub tells it.
#[derive(Deserialize)]
struct Pending {
    environment: Environment,
    current_user_can_approve: bool,
}

/// An environment by its number and name.
#[derive(Deserialize)]
struct Environment {
    id: u64,
    name: String,
}

/// The page of what was published.
#[derive(Deserialize)]
struct Page {
    html_url: String,
}

impl Api {
    /// What GitHub answers to `method` at `route` with `body`, on the login `gh` itself holds.
    fn sent(&self, method: &str, route: &str, body: &impl Serialize) -> Result<String> {
        let body = serde_json::to_vec(body).map_err(|error| GitHubError::Shape {
            what: format!("the body for {route}"),
            answer: error.to_string(),
        })?;
        self.tool
            .command(&["api", "-X", method, route, "--input", "-"])
            .env(self.tool.env.clone().without_tokens())
            .input(body)
            .answer(&self.tool.process)
    }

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

/// A body with nothing in it.
#[derive(Serialize)]
struct Nothing {}

impl Runner for Gh {
    fn branch_head(&self, repo: &Repo, branch: &str) -> Result<Sha> {
        let route = format!("repos/{repo}/commits/heads/{}", quoted_path(branch));
        Ok(self.api.seen::<CommitName>(&route)?.sha)
    }

    fn tag_head(&self, repo: &Repo, tag: &str) -> Result<Option<Sha>> {
        let route = format!("repos/{repo}/commits/tags/{}", quoted_path(tag));
        match self.api.seen::<CommitName>(&route) {
            Ok(commit) => Ok(Some(commit.sha)),
            Err(error @ GitHubError::Failed { .. }) if error.answered() => Ok(None),
            Err(error) => Err(error),
        }
    }

    fn run(&self, run: &RunRef) -> Result<ActionsRun> {
        let route = format!("repos/{}/actions/runs/{}", run.repo, run.id);
        Ok(self.api.seen::<Run>(&route)?.into())
    }

    fn waits(&self, run: &RunRef) -> Result<Vec<Waiting>> {
        let route = format!("repos/{}/actions/runs/{}/pending_deployments", run.repo, run.id);
        let pending: Vec<Pending> = self.api.seen(&route)?;
        let waiting = pending.into_iter().map(|pending| Waiting {
            id: pending.environment.id,
            name: pending.environment.name,
            approvable: pending.current_user_can_approve,
        });
        Ok(waiting.collect())
    }

    fn release(&self, repo: &Repo, id: u64) -> Result<Release> {
        self.api.seen(&format!("repos/{repo}/releases/{id}"))
    }

    fn start(&self, repo: &Repo, workflow: &str, branch: &str, inputs: &BTreeMap<String, String>) -> Result<RunRef> {
        let route = format!("repos/{repo}/actions/workflows/{}/dispatches", quoted(workflow));
        let start = Start {
            // A tag may have the branch's name.
            on: format!("refs/heads/{branch}"),
            inputs,
        };
        let out = self.api.sent("POST", &route, &start)?;
        Ok(RunRef {
            repo: repo.clone(),
            id: Api::read::<Started>(&route, &out)?.workflow_run_id,
        })
    }

    fn rerun(&self, run: &RunRef) -> Result<()> {
        let route = format!("repos/{}/actions/runs/{}/rerun", run.repo, run.id);
        self.api.sent("POST", &route, &Nothing {}).map(drop)
    }

    fn approve(&self, run: &RunRef, environment: u64) -> Result<()> {
        let route = format!("repos/{}/actions/runs/{}/pending_deployments", run.repo, run.id);
        let approved = Approved {
            environment_ids: [environment],
            state: "approved",
            comment: "",
        };
        self.api.sent("POST", &route, &approved).map(drop)
    }

    fn cancel(&self, run: &RunRef) -> Result<()> {
        let route = format!("repos/{}/actions/runs/{}/cancel", run.repo, run.id);
        self.api.sent("POST", &route, &Nothing {}).map(drop)
    }

    fn publish(&self, repo: &Repo, id: u64, publication: &Publication<'_>) -> Result<String> {
        let route = format!("repos/{repo}/releases/{id}");
        let published = Published {
            publication,
            draft: false,
            make_latest: if publication.prerelease { "false" } else { "true" },
        };
        let out = self.api.sent("PATCH", &route, &published)?;
        Ok(Api::read::<Page>(&route, &out)?.html_url)
    }
}
