//! What an act of the owner's page is checked against: a branch's and a tag's commit, a run and the environments it
//! waits for, and a release's draft. All on the login `gh` itself holds, whose rights the answers tell.

use std::collections::BTreeMap;

use co_core::{
    Repo,
    RunRef,
    Sha,
    UrlPath,
    UrlWord,
};
use serde::{
    Deserialize,
    Serialize,
};

use crate::{
    RunApproval,
    github::{
        Result,
        actions::ActionsRun,
        api::Api,
        counts::Payer,
        error::GitHubError,
        gh::Gh,
        graphql::Author,
        process::Run as _,
        rest::{
            Approval,
            ApprovalState,
            CommitName,
            MergeBase,
            Run,
        },
    },
};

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

/// All that a release is published with, so nothing of the draft goes out unread.
#[derive(Clone, Copy, Debug, Serialize)]
pub struct Publication<'a> {
    /// The tag.
    #[serde(rename = "tag_name")]
    pub tag: &'a str,
    /// The commit the tag is made at where there is none yet.
    #[serde(rename = "target_commitish")]
    pub head: &'a Sha,
    /// Its title.
    #[serde(rename = "name")]
    pub title: &'a str,
    /// Whether it is marked as not ready for production.
    pub prerelease: bool,
    /// What it says of itself.
    #[serde(rename = "body")]
    pub text: &'a str,
    /// The digest of each of its files, by name.
    #[serde(skip)]
    pub files: &'a BTreeMap<String, String>,
}

impl Release {
    /// What of it is another than in `read`, a sentence each. GitHub's digest of each file has to be there.
    pub fn changed(&self, read: &Publication<'_>) -> Vec<String> {
        let same = |Asset { name, digest }: &Asset| {
            digest.is_some() && read.files.get(name) == digest.as_ref()
        };
        let texts =
            |now: &Option<String>, was: &str| now.as_deref().unwrap_or_default() == was;
        let files = self.assets.len() == read.files.len() && self.assets.iter().all(same);
        let mut stops = Vec::new();
        if self.tag != read.tag {
            stops.push(format!(
                "The release's tag is {} now, not {}.",
                self.tag, read.tag
            ));
        }
        for (same, what) in [
            (texts(&self.name, read.title), "title has changed"),
            (
                self.prerelease == read.prerelease,
                "mark as a pre-release has changed",
            ),
            (texts(&self.text, read.text), "text has changed"),
            (
                files,
                "files have changed, or GitHub gives no digest of one",
            ),
        ] {
            if !same {
                stops.push(format!("The release's {what}."));
            }
        }
        stops
    }
}

/// A run with who started its latest attempt, which a run in a list tells too.
#[derive(Debug, Deserialize)]
pub(crate) struct Triggered {
    #[serde(flatten)]
    run: Run,
    /// None for a deleted account.
    triggering_actor: Option<Author>,
    /// Its title: the workflow's name for it, else what started it.
    pub(crate) display_title: String,
}

impl Triggered {
    /// GitHub's number of it, in the order runs are made.
    pub(crate) fn id(&self) -> u64 {
        self.run.id
    }

    /// Its commit.
    pub(crate) fn head(&self) -> &Sha {
        &self.run.head_sha
    }

    /// The branch it runs on; empty for none.
    pub(crate) fn branch(&self) -> &str {
        self.run.head_branch.as_deref().unwrap_or_default()
    }

    /// Its latest attempt, counted from 1.
    pub(crate) fn attempt(&self) -> u64 {
        self.run.run_attempt
    }

    /// Whose login started its latest attempt; empty for a deleted account.
    pub(crate) fn by(&self) -> String {
        let by = self.triggering_actor.as_ref();
        by.map(|by| by.login.to_string()).unwrap_or_default()
    }

    /// Its page, who started its latest attempt, and the run.
    pub(crate) fn read(self) -> (String, String, ActionsRun) {
        (self.run.html_url.clone(), self.by(), self.run.into())
    }
}

/// A list of runs.
#[derive(Deserialize)]
struct TriggeredRuns {
    workflow_runs: Vec<Triggered>,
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

/// An environment by its number and name.
#[derive(Deserialize)]
struct Environment {
    id: u64,
    name: String,
}

impl Api {
    /// GitHub's answer at `route`, on the login `gh` itself holds.
    fn seen<T: for<'de> Deserialize<'de>>(&self, route: &str) -> Result<T> {
        let args = ["api", route];
        let command = self
            .tool
            .command(&args)
            .env(self.tool.env.clone().without_tokens());
        let out = command.answer(&self.tool.process);
        self.counts.note(Payer::Holder, &args, &out);
        Self::read(route, &out?)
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
        let shared: MergeBase = self
            .api
            .seen(&format!("repos/{repo}/compare/{commit}...{last}"))?;
        Ok(match shared.merge_base_commit.sha == *commit {
            true => Placed::Behind(last),
            false => Placed::Elsewhere,
        })
    }

    /// The commit `tag` names; none while there is no such tag.
    pub(crate) fn tag_head(&self, repo: &Repo, tag: &str) -> Result<Option<Sha>> {
        self.ref_head(repo, "tags", tag)
    }

    /// The commit the ref `name` of `kind` stands at; none while there is no such ref.
    fn ref_head(&self, repo: &Repo, kind: &str, name: &str) -> Result<Option<Sha>> {
        let route = format!("repos/{repo}/commits/{kind}/{}", UrlPath(name));
        match self.api.seen::<CommitName>(&route) {
            Ok(commit) => Ok(Some(commit.sha)),
            Err(error @ (GitHubError::Failed { .. } | GitHubError::Refused { .. }))
                if error.answered() =>
            {
                Ok(None)
            }
            Err(error) => Err(error),
        }
    }

    /// A run at its latest attempt.
    pub fn run(&self, run: &RunRef) -> Result<ActionsRun> {
        let route = format!("repos/{}/actions/runs/{}", run.repo, run.id);
        Ok(self.api.seen::<Run>(&route)?.into())
    }

    /// A run at its latest attempt, with who started that.
    pub(crate) fn triggered(&self, run: &RunRef) -> Result<Triggered> {
        self.api
            .seen(&format!("repos/{}/actions/runs/{}", run.repo, run.id))
    }

    /// The newest runs of the workflow file `workflow` that were started by hand, newest first.
    pub(crate) fn dispatched(
        &self,
        repo: &Repo,
        workflow: &str,
    ) -> Result<Vec<Triggered>> {
        let route = format!(
            "repos/{repo}/actions/workflows/{}/runs?event=workflow_dispatch&per_page=30",
            UrlWord(workflow)
        );
        Ok(self.api.seen::<TriggeredRuns>(&route)?.workflow_runs)
    }

    /// Every answer a run got that waited for an approval, one for each environment.
    pub(crate) fn approvals(&self, run: &RunRef) -> Result<Vec<RunApproval>> {
        let route = format!("repos/{}/actions/runs/{}/approvals", run.repo, run.id);
        let answers: Vec<Approval> = self.api.seen(&route)?;
        let answers = answers.into_iter().flat_map(|answer| {
            let by = answer
                .user
                .map(|user| user.login.to_string())
                .unwrap_or_default();
            let approved = answer.state == ApprovalState::Approved;
            answer
                .environments
                .into_iter()
                .map(move |environment| RunApproval {
                    environment: environment.name,
                    by: by.clone(),
                    approved,
                })
        });
        Ok(answers.collect())
    }

    /// Why GitHub would not leave `tag` at `head` when `draft` is published; none where it would.
    pub fn tag_stop(
        &self,
        repo: &Repo,
        tag: &str,
        head: &Sha,
        draft: &Release,
    ) -> Result<Option<String>> {
        Ok(match self.tag_head(repo, tag)? {
            Some(now) if now == *head => None,
            Some(now) => Some(format!("The tag {tag} stands at {now}, not at {head}.")),
            // GitHub makes the tag where the draft says, and a branch there moves on.
            None => {
                let target = draft.target.as_str();
                let there = target == head.as_str()
                    || self.branch_head(repo, target)?.as_ref() == Some(head);
                (!there).then(|| format!("GitHub would make the tag {tag} at {target}, which is not {head}."))
            }
        })
    }

    /// Why `branch` is no longer at `head`; none where it is.
    pub fn branch_stop(
        &self,
        repo: &Repo,
        branch: &str,
        head: &Sha,
    ) -> Result<Option<String>> {
        Ok(match self.branch_head(repo, branch)? {
            Some(now) if now == *head => None,
            Some(now) => Some(format!("{branch} ends at {now} now, not at {head}.")),
            None => Some(format!("There is no branch {branch} any more.")),
        })
    }

    /// Why `run` can't be let into `environment`: it doesn't wait for that, or, where this login is to do it (`own`),
    /// GitHub lets another person approve.
    pub fn approval_stop(
        &self,
        run: &RunRef,
        environment: &str,
        own: bool,
    ) -> Result<Option<String>> {
        let waits = self.waits(run)?;
        Ok(
            match waits.iter().find(|waiting| waiting.name == environment) {
                None => Some(format!(
                    "The run doesn't wait for an approval of {environment}."
                )),
                Some(waiting) if own && !waiting.approvable => Some(format!(
                    "GitHub lets another person approve {environment}, not this account."
                )),
                Some(_) => None,
            },
        )
    }

    /// The environments whose approval a run waits for.
    pub fn waits(&self, run: &RunRef) -> Result<Vec<Waiting>> {
        let route = format!(
            "repos/{}/actions/runs/{}/pending_deployments",
            run.repo, run.id
        );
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
