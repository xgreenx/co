//! The open pull requests of a repository.

use co_core::{
    PullRequestRef,
    Repo,
    Sha,
};
use serde::Deserialize;

use crate::github::{
    graphql::Nodes,
    pull_request::OpenPull,
    stamp::Stamp,
    state::RollupState,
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
    additions: u64,
    deletions: u64,
    /// None where GitHub works out none, as for a branch that is gone.
    files: Option<Nodes<PathRaw>>,
    head: Nodes<HeadRaw>,
    commits: Nodes<HeldRaw>,
}

#[derive(Debug, Deserialize)]
struct HeadRaw {
    commit: CommitRaw,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CommitRaw {
    committed_date: Stamp,
    /// None before the first check begins.
    status_check_rollup: Option<RollupRaw>,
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
struct RollupRaw {
    state: RollupState,
}

#[derive(Debug, Deserialize)]
struct PathRaw {
    path: String,
}

impl OpenRaw {
    /// Those of `repo`.
    pub(crate) fn of(self, repo: &Repo) -> Vec<OpenPull> {
        let open = |raw: OpenPullRaw| {
            let passed = |commit: CommitRaw| {
                let checks = commit.status_check_rollup.map(|rollup| rollup.state);
                (checks == Some(RollupState::Success)).then_some(commit.committed_date.0)
            };
            let head = raw.head.nodes.into_iter().next();
            OpenPull {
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
                passed: head.and_then(|head| passed(head.commit)),
            }
        };
        self.pull_requests.nodes.into_iter().map(open).collect()
    }
}
