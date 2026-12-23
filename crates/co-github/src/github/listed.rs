//! A pull request as `gh pr view` and `gh pr list` print it.

use co_core::{PrState, PullRequestRef, Sha};
use serde::Deserialize;

use crate::github::Result;
use crate::github::error::GitHubError;
use crate::github::login::Login;
use crate::github::pull_request::{ListedPr, PullRequest};
use crate::github::stamp::Stamp;

/// A PR as `gh pr view` gives it.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ViewedPr {
    url: String,
    head_ref_oid: String,
    base_ref_name: String,
    #[serde(default)]
    base_ref_oid: String,
    author: GhAuthor,
    changed_files: u64,
    state: PrState,
    #[serde(default)]
    head_ref_name: String,
}

#[derive(Debug, Deserialize)]
struct GhAuthor {
    login: Login,
    #[serde(default)]
    is_bot: bool,
}

/// A PR of `gh pr list --json` with the paths it changes.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct NewestPr {
    url: String,
    author: GhAuthor,
    head_ref_oid: Sha,
    files: Vec<PathOnly>,
    state: PrState,
    created_at: Stamp,
    merged_at: Option<Stamp>,
}

#[derive(Debug, Deserialize)]
struct PathOnly {
    path: String,
}

impl TryFrom<NewestPr> for ListedPr {
    type Error = GitHubError;

    fn try_from(pr: NewestPr) -> Result<ListedPr> {
        Ok(ListedPr {
            reference: pr.url.parse().map_err(|_| GitHubError::Shape {
                what: "a PR".into(),
                answer: pr.url,
            })?,
            author: pr.author.login,
            head_sha: pr.head_ref_oid,
            files: pr.files.into_iter().map(|file| file.path).collect(),
            state: pr.state,
            opened: pr.created_at.0,
            merged: pr.merged_at.map(|at| at.0),
        })
    }
}

/// A PR of `gh pr list --json url,isCrossRepository`.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Listed {
    pub(crate) url: PullRequestRef,
    pub(crate) is_cross_repository: bool,
}

impl ViewedPr {
    /// The PR it reads as.
    pub(crate) fn read(self) -> Result<PullRequest> {
        let reference = self.url.parse().map_err(|_| GitHubError::Shape {
            what: "a PR".into(),
            answer: self.url,
        })?;
        Ok(PullRequest {
            reference,
            head_sha: self.head_ref_oid,
            base: self.base_ref_name,
            author: self.author.login,
            bot: self.author.is_bot,
            changed_count: self.changed_files,
            state: self.state,
            head_branch: self.head_ref_name,
            base_sha: self.base_ref_oid,
        })
    }
}
