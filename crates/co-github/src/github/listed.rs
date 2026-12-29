//! A pull request as `gh pr view` prints it.

use co_core::{
    PrState,
    Sha,
};
use serde::Deserialize;

use crate::github::{
    Result,
    error::GitHubError,
    login::Login,
    pull_request::{
        LineCounts,
        PullRequest,
    },
};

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
    #[serde(default)]
    additions: Option<u64>,
    #[serde(default)]
    deletions: Option<u64>,
    state: PrState,
    #[serde(default)]
    head_ref_name: String,
    #[serde(default)]
    is_draft: bool,
}

#[derive(Debug, Deserialize)]
struct GhAuthor {
    login: Login,
    #[serde(default)]
    is_bot: bool,
}

impl ViewedPr {
    /// The PR it reads as.
    pub(crate) fn read(self) -> Result<PullRequest> {
        let reference = self.url.parse().map_err(|_| GitHubError::Shape {
            what: "a PR".into(),
            answer: self.url,
        })?;
        let lines = self.additions.zip(self.deletions);
        Ok(PullRequest {
            reference,
            head_sha: self.head_ref_oid,
            base: self.base_ref_name,
            author: self.author.login,
            bot: self.author.is_bot,
            changed_count: self.changed_files,
            lines: lines.map(|(added, removed)| LineCounts { added, removed }),
            state: self.state,
            head_branch: self.head_ref_name,
            base_sha: self.base_ref_oid,
            draft: self.is_draft,
        })
    }
}
