//! A pull request as `gh pr view` and `gh pr list` print it.

use co_core::{PrState, PullRequestRef, Sha};
use serde::Deserialize;

use crate::github::Result;
use crate::github::error::GitHubError;
use crate::github::login::Login;
use crate::github::pull_request::PullRequest;

/// A PR as `gh pr view` gives it.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ViewedPr {
    url: String,
    head_ref_oid: Sha,
    base_ref_name: String,
    #[serde(default)]
    base_ref_oid: Option<Sha>,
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
