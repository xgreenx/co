//! The open pull requests of a repository.

use co_core::{
    PullRequestRef,
    Repo,
    Sha,
};
use serde::Deserialize;

use crate::github::{
    graphql::{
        Nodes,
        author::Author,
    },
    pull_request::OpenPull,
    stamp::Stamp,
};

/// The open pull requests of a repository.
pub(crate) const OPEN: &str = include_str!("../../../graphql/open.graphql");

/// What [`OPEN`] reads of a repository.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct OpenRaw {
    pull_requests: Nodes<OpenPullRaw>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct OpenPullRaw {
    number: u64,
    title: String,
    body: String,
    is_draft: bool,
    created_at: Stamp,
    head_ref_name: String,
    base_ref_name: String,
    is_cross_repository: bool,
    /// None for a deleted account.
    author: Option<Author>,
    additions: u64,
    deletions: u64,
    /// None where GitHub works out none, as for a branch that is gone.
    files: Option<Nodes<PathRaw>>,
    commits: Nodes<HeldRaw>,
}

#[derive(Debug, Deserialize)]
struct HeldRaw {
    commit: OidRaw,
}

#[derive(Debug, Deserialize)]
struct OidRaw {
    oid: Sha,
}

#[derive(Debug, Deserialize)]
struct PathRaw {
    path: String,
}

impl OpenRaw {
    /// Those of `repo`.
    pub(crate) fn of(self, repo: &Repo) -> Vec<OpenPull> {
        let open = |raw: OpenPullRaw| OpenPull {
            pr: PullRequestRef {
                repo: repo.clone(),
                number: raw.number,
            },
            title: raw.title,
            body: raw.body,
            draft: raw.is_draft,
            opened: raw.created_at.0,
            branch: raw.head_ref_name,
            base: raw.base_ref_name,
            fork: raw.is_cross_repository,
            ours: raw.author.is_some_and(|author| author.login.opened_by_us()),
            lines: raw.additions + raw.deletions,
            files: raw
                .files
                .map(|files| files.nodes.into_iter().map(|file| file.path).collect())
                .unwrap_or_default(),
            commits: raw
                .commits
                .nodes
                .into_iter()
                .map(|held| held.commit.oid)
                .collect(),
        };
        self.pull_requests.nodes.into_iter().map(open).collect()
    }
}
