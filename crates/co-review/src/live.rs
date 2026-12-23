//! A PR as GitHub has it while a record on it is written: its head with the review groups, base and files there, or
//! its commits for a record at another one.

use std::collections::BTreeSet;
use std::path::Path;

use co_core::{Config, Decision, GateName, Group, PrSettled, PullRequestRef, Refusal};
use co_github::{GitHub, PrState};
use co_store::task::Task;

/// A PR as GitHub has it while a record on it is written.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Live {
    /// Its head.
    pub head: String,
    /// The review groups it requires at the head, by its paths and the gate's own; the turn adds the team lead's tags
    /// standing when it is read.
    pub required: Vec<Group>,
    /// Its commits, read for a record at another commit than the head.
    pub commits: BTreeSet<String>,
    /// The base branch's tip, read with the head.
    pub base_sha: String,
    /// Every path it changes at the head.
    pub files: Vec<String>,
    /// Open, merged or closed, read with the head.
    pub state: PrState,
}

impl Live {
    /// The PR as `github` has it for a record at `sha`, else at its head: its commits when `sha` names another one;
    /// none when GitHub does not answer.
    pub fn read(github: &impl GitHub, config: &Config, pr: &PullRequestRef, sha: Option<&str>) -> Option<Live> {
        let url = pr.to_string();
        let read = || {
            let got = github.pull_request(Some(&url), None, Path::new("."))?;
            if sha.is_some_and(|sha| sha != got.head_sha) {
                let commits = github.pr_commits(pr)?.into_iter().map(String::from).collect();
                return Ok(Live {
                    head: got.head_sha,
                    commits,
                    state: got.state,
                    ..Live::default()
                });
            }
            let files = github.changed_files(&got)?;
            Ok(Live {
                required: config.required(&pr.repo, &files, GateName::Merge, &[]),
                head: got.head_sha,
                commits: BTreeSet::new(),
                base_sha: got.base_sha,
                files,
                state: got.state,
            })
        };
        read()
            .inspect_err(|error: &co_github::GitHubError| {
                tracing::warn!(pr = %url, %error, "co_review::live::Live::read: GitHub did not answer");
            })
            .ok()
    }

    /// The settle `task` lacks for the PR at `url`: GitHub reports it merged or closed, and the task records it open
    /// or settled otherwise.
    pub(crate) fn unrecorded_settle(&self, task: &Task, url: &str) -> Option<PrSettled> {
        let state = self.state.to_string();
        let recorded = task.settled.get(url).map(|settled| settled.body.state.as_str());
        (self.state != PrState::Open && recorded != Some(state.as_str())).then(|| PrSettled {
            url: url.to_owned(),
            state,
        })
    }
}

/// A record about to be written on a PR, with GitHub's answer for it: none where it did not answer.
#[derive(Clone, Copy, Debug)]
pub(crate) struct OnPr<'a> {
    /// The PR's link.
    pub url: &'a str,
    /// GitHub's answer.
    pub live: Option<&'a Live>,
}

impl<'a> OnPr<'a> {
    /// The PR as GitHub has it, when the record names its live head; refused for an approve or a typed review of any
    /// other commit, or when GitHub did not answer.
    pub fn at_head(&self, sha: &str, decision: Decision) -> Result<&'a Live, Refusal> {
        let Some(live) = self.live else {
            return Err(Refusal::new(format!(
                "GitHub did not answer, so the live head of {} is unknown: the {decision} is not recorded. Run it \
                 again once GitHub answers.",
                self.url
            )));
        };
        if sha != live.head {
            let noun = match decision {
                Decision::Approve => "an approve",
                Decision::Changes => "a changes",
            };
            let short = |sha: &str| sha.chars().take(12).collect::<String>();
            return Err(Refusal::new(format!(
                "{} is at {}, so {noun} at {sha} is not recorded: read {}..{} first, then {decision} with --sha {}",
                self.url,
                live.head,
                short(sha),
                short(&live.head),
                live.head
            )));
        }
        Ok(live)
    }

    /// The review groups a record at `sha` carries: those of the live head, none at another commit, which must be
    /// one of the PR's or one its thread holds an entry at (`in_thread`).
    pub fn groups(&self, sha: &str, in_thread: bool) -> Result<Vec<Group>, Refusal> {
        if let Some(live) = self.live
            && sha == live.head
        {
            return Ok(live.required.clone());
        }
        if in_thread || self.live.is_some_and(|live| live.commits.contains(sha)) {
            return Ok(Vec::new());
        }
        let why = match self.live {
            None => "GitHub did not answer, and".to_owned(),
            Some(live) => format!("it is no commit of {}, which is at {}, and", self.url, live.head),
        };
        Err(Refusal::new(format!(
            "nothing is recorded at {sha}: {why} the PR's thread holds no entry there."
        )))
    }

    /// The base tip a verdict at `sha` was given on: GitHub's answer when `sha` is the live head, none for another
    /// commit, whose base it does not say.
    pub(crate) fn base_at(&self, sha: &str) -> Option<&str> {
        self.live
            .filter(|live| live.head == sha)
            .map(|live| live.base_sha.as_str())
            .filter(|tip| !tip.is_empty())
    }
}
